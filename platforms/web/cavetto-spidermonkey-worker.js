import { runWasi } from "./cavetto-wasi.js";

function invalidBoot() {
  postMessage({error: "Invalid SpiderMonkey Worker startup message"});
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
  let initial;
  const input = flushStdout => {
    if (first) {
      const bytes = first;
      first = null;
      return bytes;
    }
    // Only publish the initial scene when the command is ready for another
    // record. A command that prints once and exits cannot replace a live VM.
    if (initial) {
      // A partial second record, even an unfinished UTF-8 character, would
      // otherwise be joined to the next turn after replacing the live VM.
      if (output || flushStdout()) throw Error("Unexpected extra SpiderMonkey startup response");
      postMessage(initial);
      initial = undefined;
      started = true;
    }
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
      while (output.includes("\n")) {
        const end = output.indexOf("\n");
        const record = JSON.parse(output.slice(0, end));
        if (initial) throw Error("Unexpected extra SpiderMonkey startup response");
        // Capability exchanges before startup and all later turns stay immediate.
        if (!started && Array.isArray(record?.batches)) initial = record;
        else postMessage(record);
        output = output.slice(end + 1);
      }
    });
    // A live command blocks for its next record until the host terminates it.
    postMessage({error: "SpiderMonkey Worker exited unexpectedly"});
  } catch (e) {
    postMessage({error: diagnostic || e.message});
  }
};
