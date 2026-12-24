// Drive the actual Preview boot sequence with a controllable clock and host.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import vm from "node:vm";

const runtime = await readFile(new URL("../../platforms/web/cavetto-web-runtime.js", import.meta.url), "utf8");
const start = runtime.indexOf("async function preloadDebugSource(");
const end = runtime.indexOf("async function launchPreview(", start);
assert.ok(start >= 0 && end > start);
const script = new vm.Script(runtime.slice(start, end), { filename: "cavetto-web-runtime.js" });
const turn = () => new Promise(resolve => setImmediate(resolve));

for (const stall of ["initWasm", "prepareEngine", "probeDb5Storage", "source", null]) {
  test(`Preview preparation shares one source request and deadline: ${stall ?? "ready"}`, async () => {
    const timers = new Set();
    const workers = [];
    const reads = [];
    const slow = Promise.withResolvers();
    const result = key => stall === key ? slow.promise : Promise.resolve({});
    const noop = () => {};
    const context = {
      performance: { now: () => 0 }, crypto: { randomUUID: () => "id" },
      startupStatus: {}, previewHud: {}, navigator: { platform: "Linux" },
      window: { addEventListener: noop }, document: { addEventListener: noop },
      latestBrowserReports: { crossOriginIsolated: true, sharedArrayBuffer: true },
      AbortController, AbortSignal,
      setTimeout(fn, ms) { assert.equal(ms, 30000); timers.add(fn); return fn; },
      clearTimeout(fn) { timers.delete(fn); },
      initWasm: () => result("initWasm"), prepareEngine: () => result("prepareEngine"),
      probeDb5Storage: () => result("probeDb5Storage"), populateDynamicBundles: async () => true,
      bundleUrl: "bundle.js", sourceUrl: path => path,
      async previewRequest(url, { signal }) {
        if (url === "/bridge/state") return { json: async () => ({ engine: "spidermonkey-worker", generation: 1 }) };
        reads.push(signal);
        return { json: () => result("source") };
      },
      cavetto_web_start: noop, initPreviewHud: noop, controllerId: null,
      async bootWorker(url, candidate) { workers.push(candidate); return { proof: { revision: 1 } }; },
      waitForPaintedFrame: noop, startMemoryReporting: noop, updatePreviewHud: noop, pushTelemetryNow: noop,
    };
    script.runInNewContext(context);
    const running = context.main();
    await turn();
    assert.equal(reads.length, 1);
    if (stall) {
      assert.equal(timers.size, 1);
      for (const expire of timers) expire();
      await assert.rejects(Promise.race([running, turn()]), /try again/i);
      slow.resolve({});
      await turn();
      assert.deepEqual(workers, []);
    } else {
      await running;
      assert.deepEqual(workers, [{}]);
    }
    assert.ok(reads[0].aborted);
    assert.equal(timers.size, 0);
  });
}
