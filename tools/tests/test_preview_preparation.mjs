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

const launchEnd = runtime.indexOf("const BUSY_MESSAGE", end);
assert.ok(launchEnd > end);
const launch = new vm.Script(runtime.slice(end, launchEnd), { filename: "cavetto-web-runtime.js" });

for (const alreadyRecorded of [true, false]) {
  test(`A failed Worker delivers one error before releasing Preview ownership (queued=${alreadyRecorded})`, async () => {
    const message = "trial-boot-failure";
    const pending = alreadyRecorded ? [{ source: "worker-onerror", message }] : [];
    const acknowledged = Promise.withResolvers();
    const events = [];
    const context = {
      main: async () => { throw new Error(message); },
      latestBrowserReports: { pageBootId: "faulty-release" },
      telemetrySequence: 1, latestFrameSeq: 2, startupFailed: false,
      allHostErrors: pending, pendingHostErrors: pending,
      recordHostError(item) { pending.push(item); },
      pushTelemetryNow() {
        events.push("send");
        return acknowledged.promise;
      },
    };
    launch.runInNewContext(context);
    const outcome = assert.rejects(
      context.launchPreview(() => events.push("retry")).finally(() => events.push("release")),
      /trial-boot-failure/,
    );
    await turn();
    assert.equal(context.startupFailed, true);
    assert.deepEqual(events, ["retry", "send"]);
    assert.equal(pending.length, 1);
    assert.equal(pending[0].source, alreadyRecorded ? "worker-onerror" : "startup");
    acknowledged.resolve();
    await outcome;
    assert.deepEqual(events, ["retry", "send", "release"]);
  });
}
