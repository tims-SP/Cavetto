// Cavetto Runtime — Isolated Headless Hermes WASM Eval Worker
// Executes bounded JS source (`eval_source`) or precompiled HBC v99 (`eval_hbc`)
// in Full Hermes WASM with `isolated = true` (no cavettoEmit, Inspector, rAF, or
// Capability Gateway bindings). Hard timeout cancellation is owned by the caller
// via `worker.terminate()` + spawning a fresh worker.

let hermesMod = null;
let vmHandle = 0;
let limits = {
  initHeapMb: 8,
  maxHeapMb: 64,
  maxSourceBytes: 2 * 1024 * 1024,
  enableEval: false,
};
const activeTimers = new Map();
const textEncoder = new TextEncoder();

function clearAllTimers() {
  for (const [, entry] of activeTimers.entries()) {
    clearTimeout(entry.hostId);
  }
  activeTimers.clear();
}

function parseJsonResult(raw, fallback) {
  try {
    return JSON.parse(raw);
  } catch {
    return fallback;
  }
}

function installIsolatedWasmHooks() {
  globalThis.__cavettoHermesWasmOnConsole = (_h, level, msg) => {
    self.postMessage({ type: "console", level: String(level || "log"), message: String(msg || "") });
  };

  globalThis.__cavettoHermesWasmScheduleTimer = (h, timerId, delayMs) => {
    const ms = Math.max(0, Number(delayMs) || 0);
    const hostId = setTimeout(() => {
      if (!hermesMod || vmHandle !== h) return;
      activeTimers.delete(timerId);
      hermesMod.ccall("cavetto_hermes_wasm_fire_timer", "string", ["number", "number"], [h, timerId]);
    }, ms);
    activeTimers.set(timerId, { hostId });
    return timerId;
  };

  globalThis.__cavettoHermesWasmClearTimer = (_h, timerId) => {
    const entry = activeTimers.get(timerId);
    if (!entry) return;
    clearTimeout(entry.hostId);
    activeTimers.delete(timerId);
  };
}

function createIsolatedVm() {
  if (vmHandle) {
    clearAllTimers();
    hermesMod.ccall("cavetto_hermes_wasm_destroy", null, ["number"], [vmHandle]);
    vmHandle = 0;
  }
  vmHandle = hermesMod.ccall(
    "cavetto_hermes_wasm_create",
    "number",
    ["number", "number", "number", "number"],
    [limits.initHeapMb | 0, limits.maxHeapMb | 0, limits.enableEval ? 1 : 0, 1]
  );
  if (vmHandle <= 0) {
    throw new Error("cavetto_hermes_wasm_create failed for isolated eval VM");
  }
}

function evalSourceInVm(sourceText, sourceUrl) {
  const bytes = textEncoder.encode(String(sourceText || ""));
  if (bytes.length === 0) {
    return { ok: false, failure_kind: "invalid_args", error: "eval_invalid_args: source cannot be empty" };
  }
  if (bytes.length > limits.maxSourceBytes) {
    return {
      ok: false,
      failure_kind: "limit_exceeded",
      error: `eval_limit_exceeded: source length ${bytes.length} exceeds maxSourceBytes ${limits.maxSourceBytes}`,
    };
  }
  const ptr = hermesMod._malloc(bytes.length);
  hermesMod.HEAPU8.set(bytes, ptr);
  try {
    const raw = hermesMod.ccall(
      "cavetto_hermes_wasm_eval_source",
      "string",
      ["number", "number", "number", "string"],
      [vmHandle, ptr, bytes.length, String(sourceUrl || "<cavetto-wasm-eval>")]
    );
    return parseJsonResult(raw, { ok: false, failure_kind: "parse_error", error: raw });
  } finally {
    hermesMod._free(ptr);
  }
}

function evalHbcInVm(hbcBytes) {
  if (!(hbcBytes instanceof Uint8Array) || hbcBytes.length === 0) {
    return { ok: false, failure_kind: "invalid_args", error: "invalid empty HBC buffer" };
  }
  const ptr = hermesMod._malloc(hbcBytes.length);
  hermesMod.HEAPU8.set(hbcBytes, ptr);
  try {
    const raw = hermesMod.ccall(
      "cavetto_hermes_wasm_eval_hbc",
      "string",
      ["number", "number", "number"],
      [vmHandle, ptr, hbcBytes.length]
    );
    return parseJsonResult(raw, { ok: false, failure_kind: "parse_error", error: raw });
  } finally {
    hermesMod._free(ptr);
  }
}

self.onmessage = async (ev) => {
  const msg = ev.data || {};
  try {
    if (msg.type === "init") {
      const wasmDir = msg.wasmDir || "/hermes-wasm/";
      const wasmJsUrl = msg.wasmJsUrl || `${wasmDir}hermes.js`;
      if (msg.limits && typeof msg.limits === "object") {
        limits = {
          initHeapMb: Number(msg.limits.initHeapMb ?? limits.initHeapMb),
          maxHeapMb: Number(msg.limits.maxHeapMb ?? limits.maxHeapMb),
          maxSourceBytes: Number(msg.limits.maxSourceBytes ?? limits.maxSourceBytes),
          enableEval: Boolean(msg.limits.enableEval ?? limits.enableEval),
        };
      }
      installIsolatedWasmHooks();
      const { default: CreateCavettoHermesWasm } = await import(wasmJsUrl);
      hermesMod = await CreateCavettoHermesWasm({
        locateFile: (name) => `${wasmDir}${name}`,
      });
      createIsolatedVm();
      const infoRaw = hermesMod.ccall("cavetto_hermes_wasm_build_info", "string", [], []);
      self.postMessage({
        type: "ready",
        id: msg.id ?? null,
        buildInfo: parseJsonResult(infoRaw, null),
      });
      return;
    }

    if (!hermesMod || vmHandle <= 0) {
      throw new Error("Isolated Hermes eval worker not initialized");
    }

    if (msg.type === "eval_source") {
      const res = evalSourceInVm(msg.source, msg.sourceUrl);
      self.postMessage({ type: "cmd_result", id: msg.id ?? null, ...res });
      return;
    }

    if (msg.type === "eval_hbc") {
      const bytes = msg.bytecode instanceof Uint8Array ? msg.bytecode : new Uint8Array(msg.bytecode || []);
      const res = evalHbcInVm(bytes);
      self.postMessage({ type: "cmd_result", id: msg.id ?? null, ...res });
      return;
    }

    if (msg.type === "call_global") {
      const argJson = msg.argJson === undefined || msg.argJson === null ? "" : String(msg.argJson);
      const raw = hermesMod.ccall(
        "cavetto_hermes_wasm_call_global",
        "string",
        ["number", "string", "string"],
        [vmHandle, String(msg.fnName || ""), argJson]
      );
      const res = parseJsonResult(raw, { ok: false, failure_kind: "parse_error", error: raw });
      self.postMessage({ type: "cmd_result", id: msg.id ?? null, ...res });
      return;
    }

    if (msg.type === "reset") {
      createIsolatedVm();
      self.postMessage({ type: "cmd_result", id: msg.id ?? null, ok: true });
      return;
    }
  } catch (err) {
    self.postMessage({
      type: "cmd_result",
      id: msg.id ?? null,
      ok: false,
      failure_kind: "worker_error",
      error: err?.message || String(err),
    });
  }
};
