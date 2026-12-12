import { runWasi } from "/platforms/web/cavetto-wasi.js";

// Debugger hooks are synchronous. Only the inspector Worker blocks while
// the controller and the second application keep running.
self.onmessage = async ({data:{module, mailbox}}) => {
  const count = new Int32Array(mailbox, 0, 1);
  const read = () => {
    while (Atomics.load(count, 0) === 0) Atomics.wait(count, 0, 0);
    const n = Atomics.load(count, 0);
    const bytes = n < 0 ? new Uint8Array() : new Uint8Array(mailbox, 4, n).slice();
    Atomics.store(count, 0, 0);
    return bytes;
  };
  let stdout = "", stderr = "";
  try {
    await runWasi(module, read, (fd, data) => {
      if (fd === 2) { stderr += data; return; }
      stdout += data;
      while (stdout.includes("\n")) {
        const end = stdout.indexOf("\n");
        postMessage(JSON.parse(stdout.slice(0, end)));
        stdout = stdout.slice(end + 1);
      }
    });
  } catch (error) {
    postMessage({error: String(error), stderr});
  }
};
