import { runWasi } from "./cavetto-wasi.js";

function invalidBoot() {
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
  let size;
  let first;
  try {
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
    postMessage(pending);
    pending = undefined;
    while (!Atomics.load(size, 0)) Atomics.wait(size, 0, 0);
    const frame = new Uint8Array(mailbox, 4, Atomics.load(size, 0));
    const bytes = frame.slice();
    // Do not leave a prior private document behind a shorter next message.
    frame.fill(0);
    Atomics.store(size, 0, 0);
    return bytes;
  };
  let output = "", diagnostic = "";
  try {
    await runWasi(module, input, (fd, text) => {
      if (fd === 2) {
        diagnostic = (diagnostic + text).slice(-4096);
        return;
      }
      output += text;
      const end = output.indexOf("\n");
      if (end !== -1) {
        if (pending !== undefined) throw extra();
        pending = parseRecord(output.slice(0, end));
        output = output.slice(end + 1);
        if (output.includes("\n")) throw extra();
      }
    });
    // A live command blocks for its next record until the host terminates it.
    postMessage({error: "SpiderMonkey Worker exited unexpectedly"});
  } catch (e) {
    postMessage({error: diagnostic || e.message});
  }
};
