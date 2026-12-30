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
test("a synchronous Worker send failure leaves no waiter or timer", async () => {
  const timers = new Set(), workerWaiters = new Map();
  const reason = Error("transport closed");
  const call = new vm.Script(section("function callWorker(", "function handleCapabilityCallFromWorker(")
    + "\ncallWorker").runInNewContext({
    workerWaiters, workerCmdSeq:1, performance:{now:() => 0},
    runtimeWorker:{postMessage() { throw reason; }},
    setTimeout(fn) { timers.add(fn); return fn; }, clearTimeout(fn) { timers.delete(fn); },
  });
  await assert.rejects(call("hot_reload"), error => error === reason);
  assert.equal(workerWaiters.size, 0);
  assert.equal(timers.size, 0);
});

// Keep boot, dispatch and cancellation on the production sequence and
// waiter map in each isolated runtime.
const workerRuntime = [
  section("let workerCmdSeq =", "let activePauseWaiter ="),
  section("function callWorker(", "function handleCapabilityCallFromWorker("),
  section("function bootWorker(", "async function runGatewayAndCapabilityChecks("),
];

test("retiring a Preview Worker cancels only its own pending commands", async () => {
  const timers = new Set();
  const page = {
    window: { crossOriginIsolated: true }, runeHost: {}, workerReady: false,
    frameSnapshot: () => ({}), sourceUrl: path => path, performance: { now: () => 0 },
    setTimeout(fn) { timers.add(fn); return fn; }, clearTimeout(fn) { timers.delete(fn); },
    updateMailboxUsage() {},
    SpiderMonkeyWorker: class {
      postMessage(command) {
        if (command.type === "init") this.onmessage({ data: { type: "ready" } });
        else this.command = command;
      }
    },
  };
  const {bootWorker, callWorker, workerWaiters} = new vm.Script([
    ...workerRuntime, "({bootWorker, callWorker, workerWaiters})",
  ].join("\n")).runInNewContext(page);
  const first = new AbortController(), second = new AbortController();
  await bootWorker("first", null, null, first.signal);
  const old = page.runtimeWorker;
  const retired = assert.rejects(callWorker("dispatch_events"), error => error === first.signal.reason);
  await bootWorker("second", null, null, second.signal);
  const current = page.runtimeWorker;
  const live = callWorker("dispatch_events");
  assert.equal(workerWaiters.size, 2);
  assert.equal(timers.size, 2);
  first.abort(new Error("Preview controller retired"));
  await retired;
  assert.equal(page.workerReady, true);
  assert.equal(workerWaiters.has(old.command.id), false);
  assert.equal(timers.size, 1);
  const reply = { type: "cmd_result", id: current.command.id, ok: true };
  old.onmessage({ data: {...reply, data:"retired"} });
  assert.equal(workerWaiters.has(current.command.id), true);
  current.onmessage({ data: {...reply, data:"current"} });
  assert.equal(await live, "current");
  assert.equal(workerWaiters.size, 0);
  assert.equal(timers.size, 0);
  second.abort();
  assert.equal(page.workerReady, false);
});

const owner = new vm.Script([
  section("function recordHostError(", "function escapeHtml("),
  section("function flushTelemetrySoon(", "function prepareTelemetry("),
  ...workerRuntime,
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
      postMessage(command) {
        this.command = command;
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

test("preloaded Preview passes the original startup deadline to the worker", async () => {
  const {context, pending, running} = await openPreview("module");
  context.performance.now = () => 140;
  context.cavetto_web_start = () => { context.performance.now = () => 190; };
  pending.resolve();
  await turn();
  try {
    const {type, expiresAt, candidate} = context.runtimeWorker.command;
    assert.equal(type, "init");
    assert.equal(candidate.source, "bundle");
    assert.equal(expiresAt, 30140);
  } finally {
    context.window.dispatchEvent(new Event("pagehide"));
    await running;
  }
});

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

test("Preview keeps the current Worker failure when earlier diagnostics fill the message", async () => {
  const cause = "Error: Current preview startup failure";
  const warning = "loading fixture " + "x".repeat(600);
  const boundary = cause.padEnd(511, "x");
  for (const [diagnostic, expected] of [
    [warning + "\n" + cause + "\n", cause],
    [warning + "\r\n" + cause + "\r\n    at main", cause + "\n    at main"],
    [cause + "x".repeat(600), cause.padEnd(512, "x")],
    ["short warning\n" + cause, "short warning\n" + cause],
    [warning + "\n" + boundary + "🦀", boundary],
    [boundary.slice(1) + "🦀!", boundary.slice(1) + "🦀"],
    ["\uDD80" + cause, cause],
    ["\uDD80" + boundary + "!", boundary],
  ]) {
    const { context, running, reports } = await openPreview("worker");
    context.runtimeWorker.onerror(new Error(diagnostic));
    await assert.rejects(running, error => {
      assert.equal(error.message, reports[0].hostErrors[0].message);
      assert.ok(error.message.endsWith(" " + expected));
      return true;
    });
  }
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

// Use the real command, Worker commit handler, Rune callback and frame waiter.
// The Worker can acknowledge dispatch after the first matching draw.
const inputRuntime = new vm.Script([
  section("let bridgeBatchQueue =", "let inspectorOpen ="),
  section("function hasPendingTelemetry(", "function flushTelemetrySoon("),
  section("function prepareTelemetry(", "// Private recording is armed"),
  section("function previewHostOnFrame(", "function callWorker("),
  ...workerRuntime,
  section("function waitForPaintedFrame(", "function dispatchControlEvents("),
  section("async function handleBridgeCommand(", "function startMemoryReporting("),
  'latestBrowserReports.pageBootId = "fixture";',
].join("\n"), { filename: "cavetto-web-runtime.js" });

function clickInput(page, revision) {
  return page.handleBridgeCommand({ cmd_id: `cmd-${revision}`, cmd_type: "host_input", payload: {
    action: "click", resolvedPoint: [2, 2], dispatchUntilMs: Date.now() + 10000,
    origin: { pageBootId: "fixture", generation: 1, sceneRevision: revision },
  } });
}

async function measureInput({ enabled = true, limit = 1, onReply, onDelivery, onFirst } = {}) {
  const marks = [], replies = [], waits = [];
  let now = 0;
  const packets = [];
  const noop = () => {};
  const scene = { generation: 1, sceneRevision: 1, frameSeq: 11, boundsByNode: { root: {} } };
  const canvas = {
    getBoundingClientRect: () => ({ left: 0, top: 0 }),
    dispatchEvent(event) {
      if (event.type === "click") page.activeWebInputCapture.events.push({ phase: "target", event_type: "click" });
    },
  };
  const page = {
    window: { crossOriginIsolated: true }, navigator: {}, bundleUrl: "demo", runeHost: {}, sourceUrl: x => x,
    controllerId: "fixture", bridgeEngine: "worker",
    // Keep firstFrameAtIso identical when comparing enabled and disabled packets.
    Date: class extends Date { constructor() { super(0); } },
    AbortSignal,
    inspectorOpen: false, startupPanel: {}, startupFailed: false, activeRenderer: () => "cpu",
    queueMicrotask, requestAnimationFrame: noop, flushTelemetrySoon: noop, updatePreviewHud: noop,
    setTimeout(run, delay) { waits.push(delay); return run; }, clearTimeout: noop,
    performance: {
      now: () => now,
      getEntriesByName: name => enabled && name === "cavetto.preview.measure" ? [{ detail: limit }] : [],
      mark(name, { detail }) { marks.push([name, structuredClone(detail)]); },
    },
    SpiderMonkeyWorker: class {
      postMessage() { this.onmessage({ data: { type: "ready" } }); }
      mediaFrame() {}
    },
    inputCanvas: () => canvas, MouseEvent: Event, PointerEvent: Event,
    frameSnapshot: () => ({ ...scene }),
    cavetto_web_commit_batch() {
      now = 62;
      return JSON.stringify({ ok: true, sceneRevision: ++scene.sceneRevision });
    },
    dispatchControlEvents() {
      now = 55;
      page.runtimeWorker.onmessage({ data: { type: "emit", batchJson: '{"private":"article"}' } });
      now = 70;
      page.previewHostOnFrame(++scene.frameSeq, scene.sceneRevision, true);
      now = 79;
    },
    async controllerRequest(path, { body }) {
      assert.equal(path, "/bridge/telemetry");
      packets.push(body);
      if (packets.length > 1) return onDelivery?.(packets, page, scene);
      assert.equal(JSON.parse(body).frameSeq, 12);
      // Frame 13 draws while the acknowledgement for 12 is in flight.
      now = 85;
      page.previewHostOnFrame(++scene.frameSeq, 2, true);
      if (onFirst) queueMicrotask(() => onFirst(page));
    },
    sendBridgeCmdResult(id, ok, data, error) {
      replies.push({ ok, frame: data.frameSeq, error });
      if (ok) return onReply?.(page, scene);
    },
  };
  inputRuntime.runInNewContext(page);
  await page.bootWorker("demo", null, null, new AbortController().signal);
  page.previewHostOnFrame(11, 1, true);
  now = 50;
  await clickInput(page, 1);
  return { page, marks, replies, waits, packets };
}

for (const enabled of [false, true]) {
  test(`Preview input measurements keep the first draw and do not change the command (enabled=${enabled})`, async () => {
    const { marks, replies, waits } = await measureInput({ enabled });
    assert.deepEqual(replies, [{ ok: true, frame: 13, error: undefined }]);
    assert.deepEqual(waits, [1200]);
    assert.deepEqual(marks, enabled ? [
      ["cavetto.preview.input", 1],
      ["cavetto.preview.input", {
        pageBootId: "fixture", generation: 1, beforeFrame: 11, beforeRevision: 1,
        received: 50, dispatch: 50, dispatched: 79, observedFrame: 12, acknowledgedFrame: 12, revision: 2, frame: 13,
        commit: { start: 55, end: 62, revision: 2, draw: 70, frame: 12 },
      }],
    ] : []);
  });
}

async function keyboardInput() {
  const { page, replies } = await measureInput({ enabled: false });
  const keys = [];
  page.document = { activeElement: null };
  page.KeyboardEvent = class extends Event {
    constructor(type, init) {
      super(type, init);
      this.key = init.key;
    }
  };
  page.inputCanvas().dispatchEvent = event => keys.push([event.type, event.key]);
  page.sleep = async () => {};
  async function press(value, locator = {}) {
    await page.handleBridgeCommand({ cmd_id: "key", cmd_type: "host_input", payload: {
      action: "key_down", value, ...locator, dispatchUntilMs: Date.now() + 10000,
      origin: { pageBootId: "fixture", generation: 1, sceneRevision: 2 },
    } });
    return replies.at(-1);
  }
  return { page, keys, press };
}

test("Preview preserves digit keys and rejects non-string keys before dispatch", async () => {
  const { keys, press } = await keyboardInput();
  for (const bad of [1, false, []]) {
    const reply = await press(bad);
    assert.deepEqual(keys, []);
    assert.equal(reply.ok, false);
    assert.match(reply.error, /INVALID_ARGUMENT/);
  }
  for (const [value, name] of [["1", "1"], [undefined, "Enter"], [null, "Enter"]]) {
    const reply = await press(value);
    assert.equal(reply.ok, true, reply.error);
    assert.deepEqual(keys.splice(0), [["keydown", name], ["keyup", name]]);
  }
});

test("offsets outside a named Web control cannot send pointer events to another control", async () => {
  const { page, keys, press } = await keyboardInput();
  const bounds = { x: 10, y: 20, width: 80, height: 30 };
  const before = page.frameSnapshot();
  page.frameSnapshot = () => ({ ...before, boundsByNode: { 1: bounds } });
  const geometry = { node: 1, bounds };
  for (const action of ["click", "double_click", "change", "toggle", "input", "type"]) {
    for (const resolvedPoint of [[9, 20], [90, 25], [10, 50], [11, 19]]) {
      const result = await press("x", { action, editorNode: 1, geometry, resolvedPoint });
      assert.deepEqual(keys, []);
      assert.equal(result.ok, false);
      assert.match(result.error, /NODE_NOT_ACTIONABLE/);
    }
  }
  await press(undefined, { action: "click", geometry, resolvedPoint: [10, 20] });
  assert.equal(keys.filter(([name]) => name === "click").length, 1);
});

test("located keys require the same painted focus and a point inside the locator", async () => {
  const { page, keys, press } = await keyboardInput();
  const bounds = { x: 10, y: 20, width: 80, height: 30 };
  const before = page.frameSnapshot();
  const paint = focusedNode => {
    page.frameSnapshot = () => ({ ...before, focusedNode, boundsByNode: { 1: bounds, 2: bounds } });
  };
  const target = { resolvedPoint: [10, 20], geometry: { node: 1, keyFocus: 2, bounds } };
  for (const focused of [null, 1, 3]) {
    paint(focused);
    assert.equal((await press("Enter", target)).ok, false);
    assert.deepEqual(keys, []);
  }
  paint(2);
  assert.equal((await press("Enter", { ...target, resolvedPoint: [90, 30] })).ok, false);
  assert.equal((await press("Enter", { resolvedPoint: [10, 20] })).ok, false);
  assert.deepEqual(keys, []);
  assert.equal((await press("Enter", target)).ok, true);
  assert.deepEqual(keys.splice(0), [["keydown", "Enter"], ["keyup", "Enter"]]);
  paint(null);
  assert.equal((await press("Tab")).ok, true);
  assert.deepEqual(keys, [["keydown", "Tab"], ["keyup", "Tab"]]);
});

test("Preview keys bypass the toolbar while Rune editor keys keep their destination", async () => {
  const { page, keys, press } = await keyboardInput();
  const field = [];
  page.document.activeElement = {
    tabIndex: 0, matches: () => true, dispatchEvent: event => field.push(event.type),
  };
  assert.equal((await press("Enter")).ok, true);
  assert.deepEqual(keys.splice(0), [["keydown", "Enter"], ["keyup", "Enter"]]);
  assert.deepEqual(field, []);
  page.document.activeElement.tabIndex = -1;
  assert.equal((await press("Home")).ok, true);
  assert.deepEqual(field, ["keydown", "keyup"]);
  assert.deepEqual(keys, []);
});

test("only a user Escape closes the Inspector during a Preview session", async () => {
  const { page, keys, press } = await keyboardInput();
  let escape;
  const controls = [];
  page.document.addEventListener = (type, fn) => { if (type === "keydown") escape = fn; };
  page.panel = null;
  page.inspectorOpen = true;
  page.refreshPreviewInspector = async () => {};
  page.inspBtn = { click: () => controls.push("close"), focus: () => controls.push("focus") };
  new vm.Script(section('document.addEventListener("keydown", event => {',
    'document.querySelectorAll(".cavetto-insp-tab")')).runInNewContext(page);
  const canvas = page.inputCanvas();
  const deliver = canvas.dispatchEvent;
  canvas.dispatchEvent = event => {
    if (event.type === "keydown") escape(event);
    if (!event.defaultPrevented) deliver(event);
  };
  for (const action of ["key_down", "dismiss"]) {
    const reply = await press("Escape", { action });
    assert.equal(reply.ok, true, reply.error);
    assert.deepEqual(controls, []);
    assert.deepEqual(keys.splice(0), [["keydown", "Escape"], ["keyup", "Escape"]]);
  }
  escape(new page.KeyboardEvent("keydown", { key: "Escape", cancelable: true }));
  assert.deepEqual(controls, ["close", "focus"]);
});

const inFlightMark = ["cavetto.preview.input", {
  forInput: 1, pageBootId: "fixture", generation: 1, revision: 2, frame: 13,
}];

async function inputWithDelayedAck() {
  const ack = Promise.withResolvers();
  let sending;
  const sample = await measureInput({
    onFirst(page) { sending = page.pushTelemetryNow(() => true); },
    onDelivery: packets => packets.length === 2 ? ack.promise : undefined,
  });
  return { ...sample, ack, sending };
}

test("a flush joining the first send can finish after the command response", async () => {
  const { packets, marks, replies, ack, sending } = await inputWithDelayedAck();
  assert.deepEqual(replies, [{ ok: true, frame: 13, error: undefined }]);
  assert.deepEqual(packets.map(body => JSON.parse(body).frameSeq), [12, 13]);
  assert.equal(marks.length, 2);
  ack.resolve();
  await sending;
  assert.deepEqual(marks.slice(2), [inFlightMark]);
  assert.equal(marks[1][1].commit.frame, 12);
  assert.equal(marks[1][1].acknowledgedFrame, 12);
});

test("an ACK arriving after the next input starts cannot extend the previous sample", async () => {
  const { page, packets, marks, replies, ack, sending } = await inputWithDelayedAck();
  const second = clickInput(page, 2);
  ack.resolve();
  await Promise.all([second, sending]);
  assert.deepEqual(replies.map(r => [r.ok, r.frame]), [[true, 13], [true, 14]]);
  assert.deepEqual(packets.map(body => JSON.parse(body).frameSeq), [12, 13, 14]);
  assert.equal(marks.length, 2);
});

test("only positive safe integer limits opt into input measurement", async () => {
  for (const limit of [null, true, false, 0, -1, 1.5, "5", NaN, Infinity, Number.MAX_SAFE_INTEGER + 1]) {
    const { marks, replies } = await measureInput({ limit });
    assert.deepEqual(marks, []);
    assert.deepEqual(replies, [{ ok: true, frame: 13, error: undefined }]);
  }
});

test("the ninth command invalidates a delayed ACK even with an oversized sample request", async () => {
  const ack = Promise.withResolvers();
  let sending;
  const { page, marks, packets, replies, waits } = await measureInput({
    limit: Number.MAX_SAFE_INTEGER,
    onDelivery(packets, page, scene) {
      if (packets.length === 8) {
        page.previewHostOnFrame(++scene.frameSeq, scene.sceneRevision, true);
        queueMicrotask(() => { sending = page.pushTelemetryNow(() => true); });
      }
      if (packets.length === 9) return ack.promise;
    },
  });
  for (let i = 2; i <= 8; i++) await clickInput(page, i);
  assert.equal(packets.length, 9);
  assert.equal(marks.length, 9);
  assert.equal(marks.at(-1)[1].acknowledgedFrame, 20);
  assert.equal(marks.at(-1)[1].frame, 21);
  const ninth = clickInput(page, 9);
  ack.resolve();
  await Promise.all([ninth, sending]);
  assert.deepEqual(marks.slice(1).map(([, sample]) => sample.revision), [2, 3, 4, 5, 6, 7, 8, 9]);
  assert.deepEqual(waits, Array(9).fill(1200));
  assert.deepEqual(packets.slice(-3).map(body => JSON.parse(body).frameSeq), [20, 21, 22]);
  assert.deepEqual(replies.at(-1), { ok: true, frame: 22, error: undefined });
});

function dropSecondAck(packets) {
  if (packets.length === 2) throw Error("lost ACK");
}

test("only a successful in-window retry can prove another frame, once, without changing the packet", async () => {
  const probe = {
    async onReply(page) {
      await assert.rejects(page.pushTelemetryNow(), /lost ACK/);
      await page.pushTelemetryNow(() => false);
      await page.pushTelemetryNow();
    },
    onDelivery: dropSecondAck,
  };
  const { marks, packets, replies } = await measureInput(probe);
  assert.deepEqual(replies, [{ ok: true, frame: 13, error: undefined }]);
  assert.deepEqual(packets.map(body => JSON.parse(body).telemetrySeq), [1, 2, 2, 3]);
  assert.equal(packets[1], packets[2]);
  assert.deepEqual(marks.slice(2), [inFlightMark]);
  const disabled = await measureInput({ ...probe, enabled: false });
  assert.deepEqual(disabled.packets, packets);
  assert.deepEqual(disabled.marks, []);
});

test("a lost ACK or a send starting after the command closes is not evidence", async () => {
  const { marks, page, packets } = await measureInput({
    async onReply(page) { await assert.rejects(page.pushTelemetryNow(), /lost ACK/); },
    onDelivery: dropSecondAck,
  });
  assert.equal(marks.length, 2);
  await page.pushTelemetryNow();
  assert.deepEqual(packets.map(body => JSON.parse(body).telemetrySeq), [1, 2, 2, 3]);
  assert.equal(marks.length, 2);
});

test("a different origin, unseen revision or draw after the returned frame cannot qualify", async () => {
  for (const change of [
    (page, scene) => { scene.generation++; },
    (page, scene) => { scene.sceneRevision++; },
    (page, scene) => { page.previewHostOnFrame(++scene.frameSeq, 2, true); },
    (page, scene) => { page.previewHostOnFrame(scene.frameSeq, 1, true); },
    page => { vm.runInContext('latestBrowserReports.pageBootId = "other"', page); },
  ]) {
    const { marks, packets, replies } = await measureInput({
      onReply(page, scene) {
        change(page, scene);
        return page.pushTelemetryNow();
      },
    });
    assert.deepEqual(replies, [{ ok: true, frame: 13, error: undefined }]);
    assert.equal(packets.length, 2);
    assert.equal(marks.length, 2);
  }
});
