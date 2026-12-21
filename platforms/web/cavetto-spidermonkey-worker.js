import { runWasi } from "./cavetto-wasi.js";

// Blocking stdin stays on the Worker. The UI posts one bounded event batch
// at a time and can terminate this Worker even during non-returning JS.
self.onmessage = async ({data: {module, boot, mailbox}}) => {
  const size = new Int32Array(mailbox, 0, 1);
  let first = new TextEncoder().encode(JSON.stringify(boot) + "\n");
  const input = () => {
    if (first) {
      const bytes = first;
      first = null;
      return bytes;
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
        postMessage(JSON.parse(output.slice(0, end)));
        output = output.slice(end + 1);
      }
    });
  } catch (e) {
    postMessage({error: diagnostic || e.message});
  }
};
