import { runWasi } from "/platforms/web/cavetto-wasi.js";

self.onmessage = async ({data: {module, input}}) => {
  let bytes = new TextEncoder().encode(JSON.stringify(input));
  let output = "", diagnostic = "";
  try {
    await runWasi(module, () => {
      const chunk = bytes;
      bytes = new Uint8Array();
      return chunk;
    }, (fd, text) => {
      if (fd === 1) output += text;
      else diagnostic += text;
    });
    postMessage({turns: output.trim().split("\n").map(line => JSON.parse(line))});
  } catch (e) {
    postMessage({error: e.message, diagnostic, wroteOutput: output.length > 0});
  }
};
