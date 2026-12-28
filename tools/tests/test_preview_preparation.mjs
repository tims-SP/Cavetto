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
      latestFrameSeq: 1, latestPaintedRev: 1,
      waitForPaintedFrame: async () => ({ frameSeq: 1, sceneRevision: 1 }),
      startMemoryReporting: noop, updatePreviewHud: noop, pushTelemetryNow: noop,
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

// Keep the controller, Worker callbacks and frame waiter real. The browser can
// still deliver a queued reply after aborting the fetch or leaving the page.
const entry = runtime.indexOf("export async function startPreview(", launchEnd);
assert.ok(entry > launchEnd);
function section(first, next) {
  const from = runtime.indexOf(first);
  const to = runtime.indexOf(next, from);
  assert.ok(from >= 0 && to > from, first);
  return runtime.slice(from, to);
}
const owner = new vm.Script([
  section("function recordHostError(", "function escapeHtml("),
  section("function flushTelemetrySoon(", "function prepareTelemetry("),
  section("function bootWorker(", "async function runGatewayAndCapabilityChecks("),
  section("function waitForPaintedFrame(", "function checkedInputScene("),
  runtime.slice(start, entry), runtime.slice(entry + "export ".length),
].join("\n"), { filename: "cavetto-web-runtime.js" });

async function openPreview(pause, locks) {
  const connection = Promise.withResolvers();
  const pending = Promise.withResolvers();
  const events = [], timers = new Set(), reports = [];
  const noop = () => {};
  const window = Object.assign(new EventTarget(), { crossOriginIsolated: true });
  const frameWaiters = new Set();
  const ready = () => context.runtimeWorker.onmessage({ data: { type: "ready", proof: { revision: 1 } } });
  const paint = () => {
    context.latestFrameSeq = context.latestPaintedRev = 1;
    for (const inspect of frameWaiters) inspect();
  };
  const response = (phase, value) => ({
    ok: true, json() { events.push(phase); return phase === pause ? pending.promise.then(() => value) : value; },
  });
  const context = {
    window, document: new EventTarget(), navigator: { platform: "Linux", locks }, AbortController, AbortSignal, Headers,
    cavettoWebFetch: noop, previewCapabilityCall: noop, trackFileGestures: noop,
    previewHostOnEvents: noop, previewHostOnCapture: noop, previewHostOnFrame: noop,
    performance: { now: () => 0 }, crypto: { randomUUID: () => "page" },
    startupStatus: {}, previewHud: { inert: true }, startupFailed: false,
    latestBrowserReports: { crossOriginIsolated: true, sharedArrayBuffer: true },
    latestFrameSeq: 0, latestPaintedRev: 0, latestFrameAt: 0, frameWaiters, telemetrySequence: 0,
    workerReady: false, runeHost: {}, recordingCapture: null, bundleUrl: "bundle.js", sourceUrl: path => path,
    setTimeout(fn) { timers.add(fn); return fn; }, clearTimeout(fn) { timers.delete(fn); },
    async previewRequest(url, options) {
      if (url === "/bridge/controller") {
        if (context.connected) throw Object.assign(Error("Already active"), { status: 409 });
        context.connected = true;
        options.signal.addEventListener("abort", () => connection.reject(options.signal.reason), { once: true });
        return { headers: new Headers({ "X-Cavetto-Controller": "owner" }), text: () => connection.promise };
      }
      if (url === "/bridge/state") return response("state", { engine: "spidermonkey-worker", generation: 1 });
      if (url === "bundle.js") {
        context.sourceSignal = options.signal;
        return response("source", { source: "bundle" });
      }
      assert.equal(options.headers.get("X-Cavetto-Controller"), "owner");
      if (url === "/bridge/poll") return response("poll", { watchFailure: "stale" });
      assert.equal(url, "/bridge/telemetry");
      reports.push(JSON.parse(options.body));
    },
    initWasm: () => pause === "module" ? pending.promise : Promise.resolve(),
    prepareEngine: async () => {}, probeDb5Storage: async () => {}, populateDynamicBundles: async () => true,
    cavetto_web_start() { events.push("host"); }, initPreviewHud: noop,
    frameSnapshot: () => ({ frameSeq: 1, sceneRevision: 1, boundsByNode: { root: {} } }),
    SpiderMonkeyWorker: class {
      postMessage() {
        events.push("worker");
        if (pause !== "worker") ready();
        if (pause === "poll") paint();
      }
    },
    showHostErrorBanner: noop, allHostErrors: [], pendingHostErrors: [], telemetryTimer: null, retryDelay: 0,
    startMemoryReporting() { events.push("interactive"); },
    updatePreviewHud: noop, pushTelemetryNow: noop, updateWatchFeedback() { events.push("feedback"); },
    sleep: () => new Promise(() => {}),
  };
  owner.runInNewContext(context);
  const running = context.startPreview(() => events.push("retry"));
  await turn();
  return { context, pending, connection, running, events, timers, reports, ready, paint };
}

const startupHud = new vm.Script(section("function updatePreviewHud(", "function inspectorNodeId("));
for (const change of ["none", "frame", "revision"]) {
  test(`startup HUD reuses only the confirmed paint (intervening change: ${change})`, async () => {
    const {context, paint, running} = await openPreview("paint");
    const frame = {}, revision = {};
    let reads = 0;
    context.document.getElementById = id => ({"cavetto-hud-frame": frame, "cavetto-hud-rev": revision})[id];
    context.latestActivePause = null;
    context.activeRenderer = () => "cpu";
    context.updateRenderInfo = () => {};
    context.frameSnapshot = () => {
      reads++;
      return {frameSeq: context.latestFrameSeq, sceneRevision: context.latestPaintedRev, boundsByNode: {root: {}}};
    };
    startupHud.runInNewContext(context);

    paint();
    // The waiter is resolved. Its continuation runs in the next microtask.
    if (change === "frame") context.latestFrameSeq++;
    if (change === "revision") context.latestPaintedRev++;
    await turn();
    assert.equal(frame.textContent, change === "frame" ? "2" : "1");
    assert.equal(revision.textContent, change === "revision" ? "2" : "1");
    assert.equal(reads, change === "none" ? 1 : 2);
    context.window.dispatchEvent(new Event("pagehide"));
    await running;
  });
}

for (const phase of ["state", "source", "worker", "paint", "poll"]) {
  test(`Preview drops late ${phase} results after its controller closes`, async () => {
    const { context, pending, connection, running, events, timers, ready, paint } = await openPreview(phase);
    if (phase === "paint") assert.equal(context.frameWaiters.size, 1);
    else assert.equal(events.at(-1), phase);
    const before = events.slice();
    connection.resolve();
    await assert.rejects(running, /Preview controller closed/);
    if (phase === "worker") {
      ready();
      context.runtimeWorker.onerror(new Error("late failure"));
    }
    if (phase === "paint") paint();
    pending.resolve();
    await turn();
    assert.deepEqual(events, before);
    assert.deepEqual(context.pendingHostErrors, []);
    assert.equal(timers.size, 0);
    assert.equal(context.frameWaiters.size, 0);
    if (phase === "worker") assert.equal(context.workerReady, false);
    if (phase === "source") assert.equal(context.sourceSignal.aborted, true);
    if (phase !== "poll") assert.equal(context.previewHud.inert, true);
  });
}

test("pagehide cancels source preparation without offering retry for a late failure", async () => {
  const { context, pending, running, events, timers, reports } = await openPreview("source");
  context.window.dispatchEvent(new Event("pagehide"));
  await running;
  pending.reject(new Error("late source failure"));
  await turn();
  assert.deepEqual(events, ["state", "source"]);
  assert.deepEqual(reports, []);
  assert.equal(context.sourceSignal.aborted, true);
  assert.equal(timers.size, 0);
});

test("a live module failure reports once under its controller and aborts preparation", async () => {
  const { context, pending, running, events, timers, reports } = await openPreview("module");
  pending.reject(new Error("broken module"));
  await assert.rejects(running, /Could not initialize Rune WebAssembly/);
  assert.deepEqual(events, ["state", "source", "retry"]);
  assert.equal(reports.length, 1);
  assert.equal(reports[0].hostErrors.length, 1);
  assert.match(reports[0].hostErrors[0].message, /Could not initialize Rune WebAssembly/);
  assert.equal(context.sourceSignal.aborted, true);
  assert.equal(timers.size, 0);
});

test("a reported startup error cannot queue telemetry retries after releasing the controller", async () => {
  const { context, running, reports, timers } = await openPreview("worker");
  context.runtimeWorker.onerror(new Error("worker failed"));
  assert.equal(timers.size, 1);
  await assert.rejects(running, /worker failed/);
  assert.equal(reports.length, 1);
  assert.match(reports[0].hostErrors[0].message, /worker failed/);
  assert.equal(timers.size, 0);
  context.flushTelemetrySoon();
  assert.equal(timers.size, 0);
});

test("a second Preview start cannot retire the current controller", async () => {
  const { context, pending, running, events, reports } = await openPreview("module");
  await assert.rejects(context.startPreview(), /already active/i);
  assert.equal(context.startupFailed, false);
  pending.reject(new Error("broken module"));
  await assert.rejects(running, /Could not initialize Rune WebAssembly/);
  assert.deepEqual(events, ["state", "source", "retry"]);
  assert.equal(reports.length, 1);
});

test("a late Web Lock grant cannot open a departed Preview", async () => {
  const grant = Promise.withResolvers();
  const { context, running, events } = await openPreview("lock", {
    async request(_key, _options, run) { await grant.promise; return run({}); },
  });
  context.window.dispatchEvent(new Event("pagehide"));
  grant.resolve();
  await turn();
  assert.deepEqual(events, []);
  assert.ok(!context.connected);
  await running;
});

test("controller loss cancels preparation before the browser finishes releasing its lock", async () => {
  const release = Promise.withResolvers();
  const { connection, pending, running, events } = await openPreview("source", {
    async request(_key, _options, run) {
      try { return await run({}); }
      finally { await release.promise; }
    },
  });
  connection.resolve();
  await turn();
  pending.resolve();
  await turn();
  release.resolve();
  await assert.rejects(running, /Preview controller closed/);
  assert.deepEqual(events, ["state", "source"]);
});

// Use the real frame callback, snapshot packaging and delivery queue. Advance
// only the browser timer and the bridge acknowledgement, never the wall clock.
const telemetry = new vm.Script([
  section("let bridgeBatchQueue =", "let inspectorOpen ="),
  section("function recordHostError(", "function escapeHtml("),
  section("function hasPendingTelemetry(", "// Private recording is armed"),
  section("function previewHostOnFrame(", "function callWorker("),
].join("\n"), { filename: "cavetto-web-runtime.js" });

function framePublisher() {
  const timers = new Map(), sent = [], replies = [], errors = [];
  const snapshot = { frameSeq: 0, sceneRevision: 0, boundsByNode: { root: {} } };
  let snapshots = 0;
  const page = {
    window: {}, navigator: {}, bundleUrl: "fixture", controllerId: "owner", bridgeEngine: "worker",
    startupFailed: false, startupPanel: {}, runtimeWorker: null, performance: { now: () => 1 },
    inspectorOpen: false, latestInspectorData: null,
    AbortSignal, activeRenderer: () => "cpu", inputCanvas: () => null, updatePreviewHud() {},
    showHostErrorBanner(message) { errors.push(message); },
    frameSnapshot() { snapshots++; return snapshot; },
    setTimeout(fn, ms) { timers.set(fn, ms); return fn; }, clearTimeout(fn) { timers.delete(fn); },
    async controllerRequest(path, { body }) {
      assert.equal(path, "/bridge/telemetry");
      sent.push(body);
      if (replies.length) await replies.shift();
    },
  };
  telemetry.runInNewContext(page);
  return {
    page, sent, errors, snapshots: () => snapshots,
    paint(frame) {
      snapshot.frameSeq = snapshot.sceneRevision = frame;
      page.previewHostOnFrame(frame, frame, true);
    },
    hold() {
      const ack = Promise.withResolvers();
      replies.push(ack.promise);
      return ack;
    },
    fire(delay) {
      assert.deepEqual([...timers.values()], [delay]);
      const [run] = timers.keys();
      timers.delete(run);
      return run();
    },
  };
}

test("an acknowledged first frame makes its scheduled flush idle but explicit refresh still works", async () => {
  const p = framePublisher();
  p.paint(1);
  await p.page.pushTelemetryNow();
  await p.fire(30);
  assert.equal(p.snapshots(), 1);
  assert.equal(p.sent.length, 1);
  await p.page.pushTelemetryNow();
  assert.equal(p.snapshots(), 2);
  assert.deepEqual(p.sent.map(body => JSON.parse(body).telemetrySeq), [1, 2]);
});

test("a newer frame or an error on the same frame still reaches the bridge", async () => {
  const p = framePublisher();
  p.paint(1);
  await p.page.pushTelemetryNow();
  p.paint(2);
  await p.fire(30);
  p.page.recordHostError({ source: "rune", message: "test error" });
  await p.fire(30);
  assert.deepEqual(p.sent.map(body => JSON.parse(body).frameSeq), [1, 2, 2]);
  assert.equal(JSON.parse(p.sent[2]).hostErrors[0].message, "test error");
});

async function loseAck(p) {
  const dropped = p.hold();
  const sending = p.fire(30);
  dropped.reject(Error("lost acknowledgement"));
  await sending;
  assert.match(p.errors.at(-1), /lost acknowledgement/);
}

test("a background retry sends only the original bytes and preserves exponential backoff", async () => {
  const p = framePublisher();
  let inspections = 0;
  p.page.inspectorOpen = true;
  p.page.refreshPreviewInspector = async () => { inspections++; };
  p.paint(1);
  await loseAck(p);
  const dropped = p.hold();
  const sending = p.fire(250);
  dropped.reject(Error("dropped again"));
  await sending;
  await p.fire(500);
  assert.deepEqual(p.sent, [p.sent[0], p.sent[0], p.sent[0]]);
  assert.equal(p.snapshots(), 1);
  assert.equal(inspections, 1, "the visible inspector refreshes after acknowledgement");
});

test("an old frame timer cannot shorten retry delay or duplicate a frame queued during retry", async () => {
  const p = framePublisher();
  p.paint(1);
  const dropped = p.hold();
  const sending = p.page.pushTelemetryNow();
  dropped.reject(Error("lost explicit ack"));
  await assert.rejects(sending, /lost explicit ack/);
  const ack = p.hold();
  const retry = p.fire(250);
  p.paint(2);
  // Until the retry is acknowledged, a new frame also uses the backoff.
  const scheduled = p.fire(250);
  ack.resolve();
  await Promise.all([retry, scheduled]);
  assert.equal(p.sent[0], p.sent[1]);
  assert.deepEqual(p.sent.map(body => JSON.parse(body).frameSeq), [1, 1, 2]);
  assert.equal(p.snapshots(), 2);
});

test("explicit refresh during a pending retry still obtains one fresh snapshot", async () => {
  const p = framePublisher();
  p.paint(1);
  await loseAck(p);
  const ack = p.hold();
  const retry = p.fire(250);
  const explicit = p.page.pushTelemetryNow();
  ack.resolve();
  await Promise.all([retry, explicit]);
  assert.equal(p.sent[0], p.sent[1]);
  assert.deepEqual(p.sent.map(body => JSON.parse(body).telemetrySeq), [1, 1, 2]);
  assert.equal(p.snapshots(), 2);
});

test("a late acknowledgement after controller release cannot publish a queued frame", async () => {
  const p = framePublisher();
  p.paint(1);
  await loseAck(p);
  const ack = p.hold();
  const retry = p.fire(250);
  p.page.controllerId = undefined;
  p.paint(2);
  ack.resolve();
  await retry;
  assert.equal(p.snapshots(), 1);
  assert.deepEqual(p.sent, [p.sent[0], p.sent[0]]);
});
