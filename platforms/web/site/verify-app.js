// Production host only. The package store stays in the page. The short-lived
// Worker can verify one buffer, with no storage, VM or installation capability.
import { runWasi } from "./cavetto-wasi.js";
import { verifierIntegrity } from "./apps/releases.js";

const imports = new Set(["fd_read", "fd_write", "environ_get", "environ_sizes_get", "clock_time_get", "proc_exit"]);
const limit = (32 << 20) + 64;
const hash = value => typeof value === "string" && /^[a-f0-9]{64}$/.test(value);
const valid = n => Number.isSafeInteger(n) && n > 0;
const slot = name => name === "a" || name === "b";
const failed = () => Error("Could not load the approved release");

async function digest(bytes) {
  const result = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(result), n => n.toString(16).padStart(2, "0")).join("");
}

// The caller holds the package selection lock and supplies the reviewed
// AppInfo identity. Only an activating trial supplies a token. Stable reopen
// reads the active slot, including a rollback below the high-water mark.
export async function loadApprovedEntry(store, {id, version, publisher, digest:expected, token}, signal) {
  signal.throwIfAborted();
  const trial = token !== undefined;
  if (typeof id !== "string" || id.length > 128 || !id.includes(".") ||
      !id.split(".").every(p => /^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/.test(p)) ||
      !valid(version) || !hash(publisher) || !hash(expected) ||
      (trial && (typeof token !== "string" || !token))) throw failed();

  async function selection() {
    const row = await store.read(id);
    if (row?.schema !== 1 || row.id !== id || row.publisher !== publisher ||
        (row.enabled !== undefined && row.enabled !== true) ||
        !valid(row.highest) || !hash(row.digest) || !Array.isArray(row.publicKey) ||
        row.publicKey.length !== 32 || !Array.from(row.publicKey).every(n =>
          Number.isInteger(n) && n >= 0 && n <= 255)) throw failed();
    const key = new Uint8Array(row.publicKey);
    if (await digest(key) !== publisher) throw failed();
    const {active, candidate} = row;
    if (active !== null && (!slot(active?.slot) || !valid(active.version) ||
        active.version > row.highest || !hash(active.digest) ||
        (active.version === row.highest && active.digest !== row.digest))) throw failed();
    if (trial ? row.state !== "activating" || candidate?.token !== token ||
        candidate.slot !== (active?.slot === "a" ? "b" : "a") ||
        row.highest !== version || row.digest !== expected :
        row.state !== "stable" || candidate !== null) throw failed();
    const release = trial ? candidate : active;
    if (release?.version !== version || release.digest !== expected) throw failed();
    signal.throwIfAborted();
    return {key, name:release.slot};
  }

  const {key, name} = await selection();
  const buffer = await store.load(id, name, limit);
  signal.throwIfAborted();
  if (!(buffer instanceof ArrayBuffer) || buffer.byteLength <= 64 || buffer.byteLength > limit) throw failed();
  const bytes = new Uint8Array(buffer);
  const worker = new Worker(new URL("./verify-app.js", import.meta.url), {type:"module"});
  let timer, cancel, entry;
  try {
    entry = await new Promise((resolve, reject) => {
      cancel = () => reject(failed());
      signal.addEventListener("abort", cancel, {once:true});
      timer = setTimeout(cancel, 15000);
      worker.onerror = worker.onmessageerror = cancel;
      worker.onmessage = ({data}) => data ? resolve(data) : cancel();
      worker.postMessage({bytes, key, expected}, [bytes.buffer, key.buffer]);
    });
  } finally {
    clearTimeout(timer);
    signal.removeEventListener("abort", cancel);
    worker.terminate();
  }
  const {info} = entry;
  if (info?.id !== id || info.version !== version || info.publisher !== publisher ||
      info.digest !== expected || (await selection()).name !== name) throw failed();
  return entry;
}

// Importing this module in the host must never install a window message handler.
if (typeof DedicatedWorkerGlobalScope !== "undefined" && self instanceof DedicatedWorkerGlobalScope) {
  self.onmessage = async ({data}) => {
    self.onmessage = null;
    try {
      self.postMessage(await verify(data));
    } catch {
      self.postMessage(null);
    }
  };
}

async function verify({bytes, key, expected, mode}) {
  const catalog = mode === 2;
  const load = expected !== undefined;
  if (catalog) {
    if (key !== undefined || load || !(bytes instanceof Uint8Array) ||
        !bytes.length || bytes.length > (512 << 10)) throw failed();
  } else if (mode !== undefined || !(key instanceof Uint8Array) || key.length !== 32 ||
      !(bytes instanceof Uint8Array) || bytes.length <= 64 || bytes.length > limit ||
      (load && !hash(expected))) throw failed();
  const module = await WebAssembly.compileStreaming(fetch("/pkg/cavetto_web_verify_app.wasm", {
    mode:"same-origin", redirect:"error", credentials:"omit", integrity:verifierIntegrity,
  }));
  if (WebAssembly.Module.imports(module).some(entry => entry.kind !== "function" ||
      entry.module !== "wasi_snapshot_preview1" || !imports.has(entry.name))) throw failed();
  const parts = catalog ? [Uint8Array.of(2)] : [Uint8Array.of(load ? 1 : 0), key];
  if (load) parts.push(new TextEncoder().encode(expected));
  parts.push(bytes);
  const outputLimit = catalog ? (512 << 10) : 4096 + (load ? bytes.length : 0);
  let output = "";
  await runWasi(module, () => parts.shift() ?? new Uint8Array(), (fd, text) => {
    if (fd !== 1 || output.length + text.length > outputLimit) throw failed();
    output += text;
  });
  if (catalog) {
    if (new TextEncoder().encode(output).length > outputLimit) throw failed();
    const result = JSON.parse(output);
    if (!Array.isArray(result?.applications)) throw failed();
    return result.applications;
  }
  const split = load ? output.indexOf("\n") : output.length;
  if (split < 1 || split > 4096) throw failed();
  const result = JSON.parse(output.slice(0, split));
  const info = load ? result?.info : result;
  if (!info || Object.keys(info).sort().join() !== "capabilities,digest,id,name,publisher,version") throw failed();
  if (!load) return info;
  const source = output.slice(split + 1);
  if (result.entry !== "app.js" || info.digest !== expected || !source ||
      result.source_digest !== await digest(new TextEncoder().encode(source)) ||
      result.code_revision !== "rev-" + result.source_digest.slice(0, 12)) throw failed();
  return {...result, source};
}
