import { capabilityReplyLimit, runWasi } from "./cavetto-wasi.js";

const bootLifetime = new AbortController();

function invalidBoot() {
  if (bootLifetime.signal.aborted) return;
  self.onmessage = invalidBoot;
  bootLifetime.abort();
  postMessage({error: "Invalid SpiderMonkey Worker startup message"});
}

const invalidResponse = () => Error("Invalid SpiderMonkey Worker response");
const isRecord = value => value !== null && typeof value === "object" && !Array.isArray(value);

function parseRecord(line) {
  let record;
  try { record = JSON.parse(line); }
  catch { throw invalidResponse(); } // A parser diagnostic can quote private input.
  if (!isRecord(record)) throw invalidResponse();
  // A capability can change storage. It must be a standalone request,
  // never a field attached to a scene, error or other response.
  if ("capability" in record && (!isRecord(record.capability) || Object.keys(record).length !== 1)) {
    throw invalidResponse();
  }
  return record;
}

self.addEventListener("messageerror", invalidBoot);

// Blocking stdin stays on the Worker. The UI posts one bounded event batch
// at a time and can terminate this Worker even during non-returning JS.
self.onmessage = async ({data}) => {
  self.onmessage = invalidBoot;
  /** @type {Int32Array} */
  let size;
  let first;
  try {
    if (!isRecord(data) || !isRecord(data.boot) || !(data.module instanceof WebAssembly.Module) ||
        !(data.mailbox instanceof SharedArrayBuffer) || data.mailbox.byteLength <= 4) return invalidBoot();
    size = new Int32Array(data.mailbox, 0, 1);
    first = new TextEncoder().encode(JSON.stringify(data.boot) + "\n");
  } catch {
    // Structured clone can carry records JSON cannot encode. Do not echo their fields.
    invalidBoot();
    return;
  }
  const {module, mailbox} = data;
  let started = false;
  let pending;
  const startup = () => !started && Array.isArray(pending?.batches);
  const extra = () => Error(startup() ? "Unexpected extra SpiderMonkey startup response" :
    "Unexpected extra SpiderMonkey response before input");
  const input = flushStdout => {
    if (first) {
      if (pending !== undefined || output || flushStdout()) throw invalidResponse();
      const bytes = first;
      first = null;
      return bytes;
    }
    // The next read is the record boundary. Until then another write can
    // invalidate a turn, even a capability request that would change storage.
    if (pending === undefined || output || flushStdout()) {
      if (startup()) throw extra();
      throw Error("Incomplete SpiderMonkey response before input");
    }
    if (startup()) started = true;
    const capability = pending.capability;
    postMessage(pending);
    pending = undefined;
    while (!Atomics.load(size, 0)) Atomics.wait(size, 0, 0);
    const length = Atomics.load(size, 0);
    const frame = new Uint8Array(mailbox, 4);
    try {
      // web_capability::exchange reads up to 128 KiB including the newline.
      // Never leave a reply suffix for the next, potentially larger event.
      if (length < 1 || length > frame.length || (capability && length > capabilityReplyLimit)) throw invalidResponse();
      const record = frame.slice(0, length);
      if (record.indexOf(10) !== length - 1) throw invalidResponse();
      return record;
    } finally {
      frame.fill(0, 0, length > 0 ? length : frame.length);
      Atomics.store(size, 0, 0);
    }
  };
  let output = "", diagnostic = "";
  try {
    await runWasi(module, input, (fd, text) => {
      if (fd === 2) {
        diagnostic = (diagnostic + text).slice(-4096);
        return;
      }
      // The buffered prefix has no newline. Only scan the newly decoded chunk.
      const end = text.indexOf("\n");
      if (end === -1) {
        output += text;
        return;
      }
      if (pending !== undefined) throw extra();
      pending = parseRecord(output + text.slice(0, end));
      output = text.slice(end + 1);
      if (output.includes("\n")) throw extra();
    }, bootLifetime.signal);
    // A live command blocks for its next record until the host terminates it.
    postMessage({error: "SpiderMonkey Worker exited unexpectedly"});
  } catch (e) {
    if (!bootLifetime.signal.aborted) postMessage({error: diagnostic || e.message});
  }
};
