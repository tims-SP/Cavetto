// Cavetto Web Preview — Dedicated Hermes WASM Worker
// Executes debug HBC v99 inside pinned facebook/hermes WASM with synchronous
// SharedArrayBuffer + Atomics debugger pause/step/breakpoint & capability calls.

let hermesMod = null;
let vmHandle = 0;
let sharedBuffer = null;
let ctrlI32 = null;
let sharedU8 = null;
let wasmDir = "/hermes-wasm/";
let currentBundleUrl = "/bundle.hbc";
let pendingDebugPauseCmdId = null;
const savedBreakpoints = [];
const activeTimers = new Map();
const textDecoder = new TextDecoder();
const textEncoder = new TextEncoder();

function postHostError(source, message, stack) {
  self.postMessage({
    type: "host_error",
    error: {
      source,
      message: String(message || "Unknown Hermes Worker error"),
      stack: stack ? String(stack) : null,
      timestampMs: Date.now(),
    },
  });
}

function clearAllTimers() {
  for (const [, entry] of activeTimers.entries()) {
    if (entry.repeat) {
      clearInterval(entry.hostId);
    } else {
      clearTimeout(entry.hostId);
    }
  }
  activeTimers.clear();
}

function evalHbcInVm(handle, payload) {
  const bytes = payload && payload.bytes ? payload.bytes : payload;
  const sourceUrl = (payload && payload.sourceUrl) || "<cavetto-wasm-js>";
  const isHbc =
    bytes.length >= 4 &&
    bytes[0] === 0xc6 &&
    bytes[1] === 0x1f &&
    bytes[2] === 0xbc &&
    bytes[3] === 0x03;
  const ptr = hermesMod._malloc(bytes.length);
  hermesMod.HEAPU8.set(bytes, ptr);
  try {
    const raw = isHbc
      ? hermesMod.ccall(
          "cavetto_hermes_wasm_eval_hbc",
          "string",
          ["number", "number", "number"],
          [handle, ptr, bytes.length]
        )
      : hermesMod.ccall(
          "cavetto_hermes_wasm_eval_source",
          "string",
          ["number", "number", "number", "string"],
          [handle, ptr, bytes.length, sourceUrl]
        );
    return JSON.parse(raw);
  } finally {
    hermesMod._free(ptr);
  }
}

function parseJsonResult(raw, fallback) {
  try {
    return JSON.parse(raw);
  } catch {
    return fallback;
  }
}

function installWasmHostHooks() {
  globalThis.__cavettoHermesWasmOnEmit = (_h, jsonStr) => {
    self.postMessage({ type: "emit", batchJson: String(jsonStr) });
    return 0;
  };

  globalThis.__cavettoHermesWasmOnEmitBinary = (_h, view) => {
    self.postMessage({ type: "emit_binary", bytes: Array.from(view || []) });
    return 0;
  };

  globalThis.__cavettoHermesWasmOnInspector = (_h, jsonStr) => {
    self.postMessage({ type: "inspector", payloadJson: String(jsonStr || "{}") });
  };

  globalThis.__cavettoHermesWasmOnResetScene = (_h) => {
    self.postMessage({ type: "reset_scene" });
  };

  globalThis.__cavettoHermesWasmOnConsole = (_h, level, msg) => {
    const lvl = String(level || "log");
    const text = String(msg || "");
    self.postMessage({ type: "console", level: lvl, message: text });
    if (lvl === "error") {
      postHostError("hermes-console", text, null);
    }
  };

  globalThis.__cavettoHermesWasmScheduleTimer = (h, timerId, delayMs, repeat) => {
    const isRepeat = !!repeat;
    const ms = Math.max(0, Number(delayMs) || 0);
    const runner = () => {
      if (!hermesMod || vmHandle !== h) return;
      if (!isRepeat) {
        activeTimers.delete(timerId);
      }
      const resRaw = hermesMod.ccall(
        "cavetto_hermes_wasm_fire_timer",
        "string",
        ["number", "number"],
        [h, timerId]
      );
      const res = parseJsonResult(resRaw, { ok: false, error: resRaw });
      if (!res.ok) {
        postHostError("hermes-timer", res.error || "Timer execution failed", null);
      } else if (hermesMod && vmHandle === h) {
        hermesMod.ccall(
          "cavetto_hermes_wasm_call_global",
          "string",
          ["number", "string", "string"],
          [h, "__cavettoTick", ""]
        );
      }
      self.postMessage({ type: "turn_idle" });
    };
    const hostId = isRepeat ? setInterval(runner, ms) : setTimeout(runner, ms);
    activeTimers.set(timerId, { hostId, repeat: isRepeat });
    return timerId;
  };

  globalThis.__cavettoHermesWasmClearTimer = (_h, timerId) => {
    const entry = activeTimers.get(timerId);
    if (!entry) return;
    if (entry.repeat) {
      clearInterval(entry.hostId);
    } else {
      clearTimeout(entry.hostId);
    }
    activeTimers.delete(timerId);
  };

  globalThis.__cavettoHermesWasmScheduleRaf = (h, rafId) => {
    const sched =
      typeof self.requestAnimationFrame === "function"
        ? self.requestAnimationFrame.bind(self)
        : (cb) => setTimeout(() => cb(performance.now()), 16);
    sched((ts) => {
      if (!hermesMod || vmHandle !== h) return;
      const resRaw = hermesMod.ccall(
        "cavetto_hermes_wasm_fire_raf",
        "string",
        ["number", "number", "number"],
        [h, rafId, Number(ts) || performance.now()]
      );
      const res = parseJsonResult(resRaw, { ok: false, error: resRaw });
      if (!res.ok) {
        postHostError("hermes-raf", res.error || "Animation frame callback failed", null);
      } else if (hermesMod && vmHandle === h) {
        hermesMod.ccall(
          "cavetto_hermes_wasm_call_global",
          "string",
          ["number", "string", "string"],
          [h, "__cavettoTick", ""]
        );
      }
      self.postMessage({ type: "turn_idle" });
    });
    return rafId;
  };

  globalThis.__cavettoHermesWasmOnAsyncDone = (_h, tag, payload) => {
    self.postMessage({ type: "async_done", tag: String(tag || ""), payload: String(payload || "") });
  };

  globalThis.__cavettoHermesWasmCapabilityCallSync = (_h, reqJson) => {
    if (!ctrlI32 || !sharedU8) {
      return JSON.stringify({ ok: false, error: "SharedArrayBuffer unavailable" });
    }
    Atomics.store(ctrlI32, 2, 0);
    self.postMessage({ type: "cap_call", reqJson: String(reqJson || "{}") });
    const waitRes = Atomics.wait(ctrlI32, 2, 0, 10000);
    if (waitRes === "timed-out") {
      return JSON.stringify({ ok: false, error: "Main-thread capability bridge timed out" });
    }
    const len = Atomics.load(ctrlI32, 3);
    Atomics.store(ctrlI32, 2, 0);
    if (len <= 0) return "{}";
    const slice = new Uint8Array(sharedBuffer, 4096, Math.min(len, sharedBuffer.byteLength - 4096));
    return textDecoder.decode(slice.slice());
  };

  globalThis.__cavettoHermesWasmWaitDebugPause = (_h, snapJson) => {
    let snapshot = {};
    try {
      snapshot = JSON.parse(String(snapJson || "{}"));
    } catch {
      snapshot = { reason: "pause", frames: [] };
    }
    Atomics.store(ctrlI32, 0, 0);
    const ackId = pendingDebugPauseCmdId;
    pendingDebugPauseCmdId = null;
    self.postMessage({
      type: "paused",
      snapshot,
      ackCmdId: ackId,
    });
    Atomics.wait(ctrlI32, 0, 0);
    const len = Atomics.load(ctrlI32, 1);
    const slice = new Uint8Array(sharedBuffer, 64, Math.min(len, 4032));
    const action = textDecoder.decode(slice.slice()) || "continue";
    Atomics.store(ctrlI32, 0, 0);
    return action;
  };
}

async function fetchHbcBytes(url) {
  const sep = url.includes("?") ? "&" : "?";
  const resp = await fetch(`${url}${sep}_t=${Date.now()}`);
  if (!resp.ok) {
    const body = await resp.text().catch(() => "");
    throw new Error(`HTTP ${resp.status} loading ${url}: ${body}`);
  }
  const sourceUrl = resp.headers.get("X-Cavetto-Source-Url") || "";
  return {
    bytes: new Uint8Array(await resp.arrayBuffer()),
    sourceUrl,
  };
}

async function createAndBootVm(bundleUrl) {
  if (vmHandle) {
    clearAllTimers();
    hermesMod.ccall("cavetto_hermes_wasm_destroy", null, ["number"], [vmHandle]);
    vmHandle = 0;
  }
  currentBundleUrl = bundleUrl || currentBundleUrl || "/bundle.hbc";
  vmHandle = hermesMod.ccall(
    "cavetto_hermes_wasm_create",
    "number",
    ["number", "number", "number", "number"],
    [0, 0, 1, 0]
  );
  hermesMod.ccall("cavetto_hermes_wasm_debugger_set_mode", null, ["number", "number"], [vmHandle, 1]);

  for (const bp of savedBreakpoints) {
    hermesMod.ccall(
      "cavetto_hermes_wasm_debugger_set_breakpoint",
      "string",
      ["number", "string", "number"],
      [vmHandle, bp.file, bp.line]
    );
  }

  const hbcBytes = await fetchHbcBytes(currentBundleUrl);
  self.postMessage({ type: "reset_scene" });
  const evalRes = evalHbcInVm(vmHandle, hbcBytes);
  if (!evalRes.ok) {
    postHostError("hermes-eval", evalRes.error || "HBC evaluation failed", null);
    throw new Error(evalRes.error || "HBC evaluation failed");
  }
  return evalRes;
}

self.onmessage = async (ev) => {
  const msg = ev.data || {};
  try {
    if (msg.type === "init") {
      sharedBuffer = msg.sharedBuffer;
      if (!(sharedBuffer instanceof SharedArrayBuffer)) {
        throw new Error("crossOriginIsolated SharedArrayBuffer is required");
      }
      ctrlI32 = new Int32Array(sharedBuffer, 0, 8);
      sharedU8 = new Uint8Array(sharedBuffer);
      wasmDir = msg.wasmDir || "/hermes-wasm/";
      const wasmJsUrl = msg.wasmJsUrl || `${wasmDir}hermes.js`;

      installWasmHostHooks();
      const { default: CreateCavettoHermesWasm } = await import(wasmJsUrl);
      hermesMod = await CreateCavettoHermesWasm({
        locateFile: (name) => `${wasmDir}${name}`,
      });

      const dbgSupported =
        hermesMod.ccall("cavetto_hermes_wasm_debugger_is_supported", "number", [], []) === 1;
      if (!dbgSupported) {
        throw new Error("hermes.wasm was built without -DHERMES_ENABLE_DEBUGGER=true");
      }

      const evalRes = await createAndBootVm(msg.bundleHbcUrl || "/bundle.hbc");
      self.postMessage({
        type: "ready",
        debuggerSupported: dbgSupported,
        bytecodeVersion: 99,
        proof: evalRes.proof || null,
        evalUs: evalRes.eval_us || 0,
      });
      return;
    }

    if (msg.type === "dispatch_events") {
      const eventsJson = JSON.stringify(msg.events || []);
      const raw = hermesMod.ccall(
        "cavetto_hermes_wasm_dispatch_events",
        "string",
        ["number", "string"],
        [vmHandle, eventsJson]
      );
      const res = parseJsonResult(raw, { ok: false, error: raw });
      if (!res.ok) {
        postHostError("hermes-dispatch", res.error || "dispatch_events failed", null);
      }
      self.postMessage({
        type: "cmd_result",
        id: msg.id,
        ok: !!res.ok,
        data: res,
        error: res.ok ? null : res.error || "dispatch_events failed",
      });
      self.postMessage({ type: "turn_idle" });
      return;
    }

    if (msg.type === "hot_reload") {
      const evalRes = await createAndBootVm(msg.bundleHbcUrl || currentBundleUrl);
      self.postMessage({
        type: "cmd_result",
        id: msg.id,
        ok: true,
        data: { reloaded: true, evalUs: evalRes.eval_us || 0, proof: evalRes.proof || null },
      });
      return;
    }

    if (msg.type === "debug_set_breakpoint") {
      const file = String(msg.file || "");
      const line = Number(msg.line) || 1;
      savedBreakpoints.push({ file, line });
      const raw = hermesMod.ccall(
        "cavetto_hermes_wasm_debugger_set_breakpoint",
        "string",
        ["number", "string", "number"],
        [vmHandle, file, line]
      );
      const res = parseJsonResult(raw, { ok: false, error: raw });
      self.postMessage({
        type: "cmd_result",
        id: msg.id,
        ok: !!res.ok,
        data: res,
        error: res.ok ? null : res.error || "set_breakpoint failed",
      });
      return;
    }

    if (msg.type === "debug_pause") {
      pendingDebugPauseCmdId = msg.id;
      const rc = hermesMod.ccall(
        "cavetto_hermes_wasm_debugger_trigger_async_pause",
        "number",
        ["number"],
        [vmHandle]
      );
      if (rc !== 0) {
        pendingDebugPauseCmdId = null;
        self.postMessage({
          type: "cmd_result",
          id: msg.id,
          ok: false,
          error: "trigger_async_pause returned non-zero",
        });
        return;
      }
      // Execute a minimal JS turn via __cavettoDispatchEvent([]) + __cavettoTick() so Hermes
      // enters the async pause handler cleanly on an active JS frame.
      const raw = hermesMod.ccall(
        "cavetto_hermes_wasm_dispatch_events",
        "string",
        ["number", "string"],
        [vmHandle, "[]"]
      );
      // After Atomics resume returns, clear any unconsumed ack id and emit turn_idle.
      if (pendingDebugPauseCmdId === msg.id) {
        pendingDebugPauseCmdId = null;
        const lastRaw = hermesMod.ccall(
          "cavetto_hermes_wasm_debugger_take_last_pause",
          "string",
          ["number"],
          [vmHandle]
        );
        const snap = parseJsonResult(lastRaw, null);
        if (snap && Array.isArray(snap.frames) && snap.frames.length > 0) {
          self.postMessage({ type: "cmd_result", id: msg.id, ok: true, data: snap });
        } else {
          self.postMessage({
            type: "cmd_result",
            id: msg.id,
            ok: false,
            data: parseJsonResult(raw, {}),
            error: "Async pause did not yield a JS pause frame",
          });
        }
      }
      self.postMessage({ type: "turn_idle" });
      return;
    }

    if (msg.type === "apply_hmr_module") {
      let raw = "{}";
      if (typeof hermesMod["_cavetto_hermes_wasm_eval_source"] === "function") {
        const sourceStr = String(msg.source || "");
        const sourceUrl = String(msg.sourceUrl || `cavetto-hmr://${msg.moduleId || "mod"}`);
        const bytes = textEncoder.encode(sourceStr);
        const ptr = hermesMod._malloc(bytes.length);
        hermesMod.HEAPU8.set(bytes, ptr);
        try {
          raw = hermesMod.ccall(
            "cavetto_hermes_wasm_eval_source",
            "string",
            ["number", "number", "number", "string"],
            [vmHandle, ptr, bytes.length, sourceUrl]
          );
        } finally {
          hermesMod._free(ptr);
        }
      } else if (msg.hbcBase64) {
        const binStr = atob(String(msg.hbcBase64));
        const bytes = new Uint8Array(binStr.length);
        for (let i = 0; i < binStr.length; i++) bytes[i] = binStr.charCodeAt(i);
        const ptr = hermesMod._malloc(bytes.length);
        hermesMod.HEAPU8.set(bytes, ptr);
        try {
          raw = hermesMod.ccall(
            "cavetto_hermes_wasm_eval_hbc",
            "string",
            ["number", "number", "number"],
            [vmHandle, ptr, bytes.length]
          );
        } finally {
          hermesMod._free(ptr);
        }
      } else {
        raw = JSON.stringify({
          ok: false,
          error: "UNSUPPORTED_CAPABILITY: hermes.wasm lacks eval_source and no hbcBase64 patch supplied",
        });
      }
      const res = parseJsonResult(raw, { ok: false, error: raw });
      self.postMessage({
        type: "cmd_result",
        id: msg.id,
        ok: !!res.ok,
        data: res,
        error: res.ok ? null : res.error || "eval_source HMR failed",
      });
      self.postMessage({ type: "turn_idle" });
      return;
    }

    if (msg.type === "read_providers") {
      const arg = msg.providerId != null ? JSON.stringify(String(msg.providerId)) : "";
      const raw = hermesMod.ccall(
        "cavetto_hermes_wasm_call_global",
        "string",
        ["number", "string", "string"],
        [vmHandle, "__cavettoReadProviders", arg]
      );
      const res = parseJsonResult(raw, { ok: false, error: raw });
      const rawStr = res.result ?? res.value;
      const val = res.ok && typeof rawStr === "string" ? parseJsonResult(rawStr, []) : rawStr;
      self.postMessage({ type: "cmd_result", id: msg.id, ok: !!res.ok, data: val, error: res.error || null });
      return;
    }

    if (msg.type === "edit_provider") {
      const arg = JSON.stringify({ providerId: msg.providerId, field: msg.field, value: msg.value });
      const raw = hermesMod.ccall(
        "cavetto_hermes_wasm_call_global",
        "string",
        ["number", "string", "string"],
        [vmHandle, "__cavettoEditProvider", arg]
      );
      const res = parseJsonResult(raw, { ok: false, error: raw });
      const rawStr = res.result ?? res.value;
      const val = res.ok && typeof rawStr === "string" ? parseJsonResult(rawStr, rawStr) : rawStr;
      self.postMessage({ type: "cmd_result", id: msg.id, ok: !!res.ok, data: val, error: res.error || null });
      self.postMessage({ type: "turn_idle" });
      return;
    }

    if (msg.type === "dispatch_store_action") {
      const arg = JSON.stringify({ storeId: msg.storeId || "default", action: msg.action });
      const raw = hermesMod.ccall(
        "cavetto_hermes_wasm_call_global",
        "string",
        ["number", "string", "string"],
        [vmHandle, "__cavettoDispatchStoreAction", arg]
      );
      const res = parseJsonResult(raw, { ok: false, error: raw });
      const rawStr = res.result ?? res.value;
      const val = res.ok && typeof rawStr === "string" ? parseJsonResult(rawStr, rawStr) : rawStr;
      self.postMessage({ type: "cmd_result", id: msg.id, ok: !!res.ok, data: val, error: res.error || null });
      self.postMessage({ type: "turn_idle" });
      return;
    }

    if (msg.type === "install_host_override") {
      const arg = JSON.stringify(msg.config || {});
      const raw = hermesMod.ccall(
        "cavetto_hermes_wasm_call_global",
        "string",
        ["number", "string", "string"],
        [vmHandle, "__cavettoInstallHostOverride", arg]
      );
      const res = parseJsonResult(raw, { ok: false, error: raw });
      const rawStr = res.result ?? res.value;
      const val = res.ok && typeof rawStr === "string" ? parseJsonResult(rawStr, rawStr) : rawStr;
      self.postMessage({ type: "cmd_result", id: msg.id, ok: !!res.ok, data: val || { applied: true }, error: res.error || null });
      return;
    }

    if (msg.type === "remove_host_override") {
      const arg = JSON.stringify({ id: String(msg.overrideId || "") });
      const raw = hermesMod.ccall(
        "cavetto_hermes_wasm_call_global",
        "string",
        ["number", "string", "string"],
        [vmHandle, "__cavettoRemoveHostOverride", arg]
      );
      const res = parseJsonResult(raw, { ok: false, error: raw });
      self.postMessage({ type: "cmd_result", id: msg.id, ok: !!res.ok, data: { removed: true }, error: res.error || null });
      return;
    }
  } catch (err) {
    postHostError("hermes-worker", err?.message || String(err), err?.stack || null);
    if (msg.id) {
      self.postMessage({
        type: "cmd_result",
        id: msg.id,
        ok: false,
        error: err?.message || String(err),
      });
    }
  }
};
