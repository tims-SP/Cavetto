import { prepareEngine, previewRequest, SpiderMonkeyWorker } from "./cavetto-spidermonkey.js";
import { fileGesture, trackFileGestures } from "./cavetto-local-file.js";
import * as runeHost from "/pkg/cavetto_rune_web_host.js";
import initWasm, {
  cavetto_web_start,
  cavetto_web_capture_frame,
  cavetto_web_validate_batches,
  cavetto_web_commit_batch,
  cavetto_web_reset_scene,
  cavetto_web_snapshot,
  cavetto_web_motion_snapshot,
  cavetto_web_motion_graph,
  cavetto_web_motion_trace,
  cavetto_web_clock_set_mode,
  cavetto_web_clock_reset,
  cavetto_web_clock_advance,
  cavetto_web_clock_step_frame,
  cavetto_web_motion_evaluate,
  cavetto_web_motion_replay_trajectory,
  cavetto_web_render_stats,
} from "/pkg/cavetto_rune_web_host.js";

/**
 * Bind a host-owned drop zone for one authorized, focused application instance.
 * Abort the scope before moving focus, revoking access or replacing the instance.
 * Dispatch takes the message inside the captured instance's queued turn.
 * It may return the promise for that turn so rejected turns release the file.
 */
export async function bindRuntimeFileDrop({zone, scope, dispatch, maxBytes = 64 * 1024}) {
  const {appId, instance, generation, signal} = scope;
  if (typeof appId !== "string" || !appId || typeof instance !== "string" || !instance ||
      !Number.isSafeInteger(generation) || generation < 1 || !(signal instanceof AbortSignal) ||
      typeof dispatch !== "function" || !Number.isSafeInteger(maxBytes) || maxBytes < 1 || maxBytes > 64 * 1024) {
    throw Error("Invalid file drop scope");
  }
  if (signal.aborted) return;
  const {bindFileDrop} = await import("./cavetto-file-drop.js");
  if (signal.aborted) return;

  const target = Object.freeze({appId, instance, generation});
  const document = zone.ownerDocument;
  let queued;
  const binding = bindFileDrop({
    zone, maxBytes,
    recipient: () => signal.aborted ? undefined : target,
    deliver(_target, file) {
      const id = {};
      queued = {id, file};
      const take = () => {
        if (signal.aborted || queued?.id !== id) return;
        const {name, bytes} = queued.file;
        queued = undefined;
        if (document.visibilityState !== "visible") return;
        return {type:"file.drop", name, bytes:Array.from(new Uint8Array(bytes))};
      };
      const release = () => { if (queued?.id === id) queued = undefined; };
      try {
        const turn = dispatch(target, take);
        if (typeof turn?.then === "function") void Promise.resolve(turn).then(release, release);
      } catch {
        release();
      }
    },
  });
  signal.addEventListener("abort", () => {
    queued = undefined;
    binding.dispose();
  }, {once:true});
  document.defaultView.addEventListener("pagehide", () => { queued = undefined; }, {signal});
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState !== "visible") queued = undefined;
  }, {signal});
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Scene batches already synchronize the tree with the bridge. Geometry polls
// must not walk and serialize every node, label and input value twice.
const frameSnapshot = () => JSON.parse(cavetto_web_snapshot(false));

// While Rune renders on the CPU, its upper, transparent canvas receives
// input. The CPU underlay disappears when WebGPU takes over.
const inputCanvas = () => document.querySelector("canvas[data-rune-canvas]");
const cpuCanvas = () => document.querySelector("canvas[data-rune-cpu]");
function activeRenderer() {
  if (!latestPaintedRev || !inputCanvas()) return null;
  return cpuCanvas() ? "cpu" : "webgpu";
}

const params = new URLSearchParams(window.location.search);
const requestedBundle = params.get("bundle") || "";
let bridgeEngine;
const bundleUrl = requestedBundle || "/bundle.js";
const sourceUrl = bundle => !bundle || bundle === "/bundle.js" ? "/bridge/source"
  : `/bridge/source?bundle=${encodeURIComponent(bundle)}`;

// ---------------------------------------------------------------------------
// 1. DB5 Honest Web Persistence (OPFS + IndexedDB when CrossOriginIsolated)
// ---------------------------------------------------------------------------
const DB_NAME = "cavetto_runtime_db";
const STORE_NAME = "kv";
const OPFS_FILE = "cavetto-evidence-db5.json";

function openIdb() {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(DB_NAME, 1);
    let blocked = false;
    req.onblocked = () => {
      blocked = true;
      reject(Error("Preview diagnostics database is in use"));
    };
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains(STORE_NAME)) {
        db.createObjectStore(STORE_NAME);
      }
    };
    req.onsuccess = () => {
      if (blocked) req.result.close();
      else resolve(req.result);
    };
    req.onerror = () => reject(req.error);
  });
}

async function db5Transaction(mode, request) {
  const db = await openIdb();
  try {
    return await new Promise((resolve, reject) => {
      const tx = db.transaction(STORE_NAME, mode);
      const req = request(tx.objectStore(STORE_NAME));
      tx.oncomplete = () => resolve(req.result ?? null);
      tx.onabort = () => reject(tx.error || Error("Preview diagnostics transaction aborted"));
    });
  } finally {
    db.close();
  }
}

async function probeDb5Storage() {
  const isolated = Boolean(window.crossOriginIsolated);
  const opfsApiPresent = Boolean(navigator.storage && typeof navigator.storage.getDirectory === "function");
  const idbApiPresent = typeof indexedDB !== "undefined";

  let priorOpfs = null;
  let priorIdb = null;
  let opfsWritable = false;

  if (isolated && opfsApiPresent) {
    try {
      const root = await navigator.storage.getDirectory();
      const fh = await root.getFileHandle(OPFS_FILE, { create: true });
      const file = await fh.getFile();
      const text = await file.text();
      if (text) {
        priorOpfs = JSON.parse(text);
      }
      opfsWritable = typeof fh.createWritable === "function";
    } catch (err) {
      priorOpfs = { error: String(err) };
    }
  }
  if (idbApiPresent) {
    try {
      priorIdb = await db5Transaction("readonly", store => store.get("db5_state"));
    } catch (err) {
      priorIdb = { error: String(err) };
    }
  }

  const db5Backend = isolated && opfsApiPresent && opfsWritable ? "web_opfs_worker" : "web_volatile_memory";
  return {
    db5Backend,
    durableWal: db5Backend === "web_opfs_worker",
    crossOriginIsolated: isolated,
    opfsApiPresent,
    opfsWritable,
    idbApiPresent,
    priorOpfs,
    priorIdb,
  };
}

async function writeDb5State(stateObj) {
  const probe = await probeDb5Storage();
  if (probe.db5Backend !== "web_opfs_worker") {
    return { persisted: false, db5Backend: probe.db5Backend, state: stateObj };
  }
  const root = await navigator.storage.getDirectory();
  const fh = await root.getFileHandle(OPFS_FILE, { create: true });
  const writable = await fh.createWritable();
  await writable.write(JSON.stringify(stateObj));
  await writable.close();

  await db5Transaction("readwrite", store => store.put(stateObj, "db5_state"));
  return { persisted: true, db5Backend: probe.db5Backend, state: stateObj };
}

// ---------------------------------------------------------------------------
// 2. Browser Network Gateway (`window.cavettoWebFetch` with SSRF + Scope Lock)
// ---------------------------------------------------------------------------
const allowedNetworkHosts = new Set();

function isPrivateOrMetadataHost(hostname) {
  const h = hostname.toLowerCase();
  if (h === "localhost" || h === "::1" || h.endsWith(".local")) return true;
  if (/^127\./.test(h)) return true;
  if (/^10\./.test(h)) return true;
  if (/^192\.168\./.test(h)) return true;
  if (/^169\.254\./.test(h)) return true;
  const m = h.match(/^172\.(\d+)\./);
  if (m && Number(m[1]) >= 16 && Number(m[1]) <= 31) return true;
  return false;
}

function isAlwaysBlockedPrivate(hostname) {
  const h = hostname.toLowerCase();
  return (
    /^10\./.test(h) ||
    /^192\.168\./.test(h) ||
    /^169\.254\./.test(h) ||
    (/^172\.(\d+)\./.test(h) && Number(h.match(/^172\.(\d+)\./)[1]) >= 16 && Number(h.match(/^172\.(\d+)\./)[1]) <= 31)
  );
}

async function cavettoWebFetch(urlStr, opts = {}) {
  let u;
  try {
    u = new URL(urlStr, window.location.href);
  } catch (e) {
    throw new Error(`INVALID_URL: ${urlStr}`);
  }
  if (isAlwaysBlockedPrivate(u.hostname)) {
    throw new Error(`SSRF_BLOCKED: private/metadata host '${u.hostname}' is denied`);
  }
  if (!allowedNetworkHosts.has(u.host)) {
    if (isPrivateOrMetadataHost(u.hostname)) {
      throw new Error(`SSRF_BLOCKED: ungranted loopback/private host '${u.host}'`);
    }
    throw new Error(`NETWORK_SCOPE_DENIED: host '${u.host}' not granted`);
  }
  const resp = await fetch(u.toString(), { ...opts, redirect: "manual" });
  if (resp.type === "opaqueredirect" || (resp.status >= 300 && resp.status < 400)) {
    const loc = resp.headers.get("Location") || "(opaque)";
    throw new Error(`SSRF_REDIRECT_BLOCKED: redirect blocked target='${loc}'`);
  }
  return resp;
}

// ---------------------------------------------------------------------------
// 3. Browser Host Capability Adapter (`__cavettoCapabilityCall`)
// ---------------------------------------------------------------------------
const volatileKv = new Map();

function previewCapabilityCall(capId, action, args = {}) {
  if (capId === "media.camera") {
    return { status: "unsupported", reason: "no active browser MediaStream camera attached" };
  }
  if (capId === "device.nfc") {
    const supported = "NDEFReader" in window;
    return { status: "unsupported", apiPresent: supported, reason: "No NFC reader attached to this preview" };
  }
  if (capId === "storage.app") {
    if (action === "set" && args?.key) {
      volatileKv.set(args.key, args.value);
      return { status: "invoked", backend: "web-volatile" };
    }
    if (action === "get" && args?.key) {
      return { status: "invoked", backend: "web-volatile", value: volatileKv.get(args.key) ?? null };
    }
    return { status: "unsupported", reason: "Unsupported storage probe" };
  }
  if (capId === "storage.sync") {
    return {
      status: "unsupported",
      reason: "UNSUPPORTED_CAPABILITY: host-directory sync is deferred across all 6 platforms (Web included)",
    };
  }
  if (capId === "file.picker") {
    return { status: "unsupported", reason: "This probe cannot open files. SDK projects require file.picker and a direct user gesture." };
  }
  if (capId === "os.health") {
    return {
      status: "invoked",
      crossOriginIsolated: Boolean(window.crossOriginIsolated),
      userAgent: navigator.userAgent,
    };
  }
  return { status: "unsupported", reason: `unsupported web capability '${capId}'` };
}

// ---------------------------------------------------------------------------
// 4. Bridge Sync, WASM Worker & Read-Only Cavetto Preview Inspector
// ---------------------------------------------------------------------------
const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder();

let sharedBuffer = null;
let ctrlI32 = null;
let sharedU8 = null;
let runtimeWorker = null;
let workerReady = false;
let workerCmdSeq = 1;
const workerWaiters = new Map();
let activePauseWaiter = null;
let activeResumeWaiter = null;
let lastResumeAction = "continue";
let inFlightDispatchCmdId = null;
const settledBridgeCmds = new Set();

let bridgeBatchQueue = [];
let pendingHostEvents = [];
let pendingHostErrors = [];
let pendingInspector = Object.create(null);
let pendingDebuggerPause = null;
let pendingDebuggerCleared = false;
let latestActivePause = null;
let allHostErrors = [];
let needSceneReset = false;
let dirtyBrowserReports = false;
let latestFrameSeq = 0;
let latestPaintedRev = 0;
let latestFrameAt = 0;
const frameWaiters = new Set();
// The startup runner opts in before navigation. Keep the bounded User Timing
// samples on this page, outside the command response and bridge telemetry.
const MAX_INPUT_SAMPLES = 8;
const MAX_EXTRA_ACKS = 8;
const inputLimit = globalThis.performance?.getEntriesByName?.("cavetto.preview.measure", "mark")[0]?.detail;
const inputSamples = Number.isSafeInteger(inputLimit) && inputLimit > 0 ? Math.min(inputLimit, MAX_INPUT_SAMPLES) : 0;
let inputNumber = 0;
let measuredInput = null;
if (inputSamples > 0) performance.mark("cavetto.preview.input", { detail: 1 });
let lastSentFrameSeq = -1;
let telemetryTimer = null;
let activeFlushPromise = null;
let telemetrySequence = 0;
let retryDelivery = null;
let retryDelay = 0;
let latestBrowserReports = {
  runtimeBuild: "metrics-v4",
  backend: "rune",
  webgpuApiPresent: Boolean(navigator.gpu),
  crossOriginIsolated: Boolean(window.crossOriginIsolated),
  sharedArrayBuffer: typeof SharedArrayBuffer !== "undefined",
  crossOriginIsolatedAtBoot: Boolean(window.crossOriginIsolated),
};
let activeBundlePath = bundleUrl;

// Read-only Inspector state
let inspectorOpen = false;
let inspectorTab = "tree";
let inspectorTimer = null;
let inspectorRequest = null;
let sourceRequest = null;
const inspectorNodes = new Map();
let latestInspectorData = null;
let selectedNodeId = null;
let hoveredNodeId = null;
const collapsedNodeIds = new Set();

function showHostErrorBanner(message, source = "host") {
  const banner = document.getElementById("cavetto-host-error-banner");
  const text = document.getElementById("cavetto-host-error-text");
  if (!banner || !text) return;
  const detail = source === "reload" ? message.replace(/^(?:Error: )+/, "") : message;
  text.textContent = `[Cavetto Web Preview Error] ${detail}`;
  banner.dataset.source = source;
  banner.classList.add("visible");
}

function recordHostError(error) {
  // Keep the same bounded history as the bridge, even while it is offline.
  for (const queue of [allHostErrors, pendingHostErrors]) {
    queue.push(error);
    if (queue.length > 50) queue.shift();
  }
  showHostErrorBanner(error.message || "Runtime Worker error");
  updatePreviewHud();
  flushTelemetrySoon();
}

function escapeHtml(str) {
  return String(str ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;");
}

async function sendBridgeCmdResult(cmdId, ok, data = {}, error = null) {
  if (!cmdId || settledBridgeCmds.has(cmdId)) return;
  settledBridgeCmds.add(cmdId);
  if (settledBridgeCmds.size > 200) {
    const first = settledBridgeCmds.values().next().value;
    settledBridgeCmds.delete(first);
  }
  const body = JSON.stringify({ cmd_id: cmdId, ok, data, error });
  for (let attempt = 0; ; attempt++) {
    try {
      await controllerRequest("/bridge/cmd-result", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body,
        signal: AbortSignal.timeout(2000),
      });
      return;
    } catch (failure) {
      // Resend the result only. Never execute a command twice if its HTTP
      // response disappeared after a committed reload, input or file write.
      if (attempt || !["TypeError", "TimeoutError"].includes(failure.name)) {
        showHostErrorBanner("Command acknowledgement failed. " + failure.message);
        throw failure;
      }
    }
  }
}

function hasPendingTelemetry() {
  return (
    retryDelivery !== null ||
    bridgeBatchQueue.length > 0 ||
    (pendingHostEvents.length > 0 && latestPaintedRev > 0) ||
    pendingHostErrors.length > 0 ||
    Boolean(pendingDebuggerPause) ||
    pendingDebuggerCleared ||
    dirtyBrowserReports ||
    (!needSceneReset && Object.keys(pendingInspector).length > 0) ||
    latestFrameSeq !== lastSentFrameSeq
  );
}

function flushTelemetrySoon() {
  if (!controllerId || telemetryTimer) return;
  const owner = controllerId;
  telemetryTimer = setTimeout(async () => {
    telemetryTimer = null;
    try {
      // An explicit flush can acknowledge the frame before this timer runs.
      await pushTelemetryNow(() => controllerId === owner && hasPendingTelemetry());
    } catch (error) {
      if (controllerId === owner) showHostErrorBanner("Web Preview could not synchronize with the host. " + error.message);
    }
  }, Math.max(30, retryDelay));
}

function prepareTelemetry() {
  const snap = frameSnapshot();
  const batches = bridgeBatchQueue.splice(0, bridgeBatchQueue.length);
  const hostEvents = latestPaintedRev > 0 && latestPaintedRev === snap.sceneRevision
    ? pendingHostEvents.splice(0, pendingHostEvents.length) : [];
  const hostErrors = pendingHostErrors.splice(0, pendingHostErrors.length);
  dirtyBrowserReports = false;
  const resetScene = telemetrySequence === 0 || (needSceneReset && batches.length > 0);
  if (resetScene) {
    needSceneReset = false;
  }
  const debuggerPause = pendingDebuggerPause;
  pendingDebuggerPause = null;
  const debuggerCleared = pendingDebuggerCleared;
  pendingDebuggerCleared = false;

  const frameSeqToSend = Number(snap.frameSeq || latestFrameSeq || 0);
  const canvas = inputCanvas();
  const rect = canvas ? canvas.getBoundingClientRect() : { left: 0, top: 0, width: 0, height: 0 };

  latestBrowserReports.renderer = activeRenderer();
  latestBrowserReports.windowGeometry = {
    screenX: window.screenX,
    screenY: window.screenY,
    outerWidth: window.outerWidth,
    outerHeight: window.outerHeight,
    innerWidth: window.innerWidth,
    innerHeight: window.innerHeight,
    canvasLeft: rect.left,
    canvasTop: rect.top,
    canvasWidth: rect.width,
    canvasHeight: rect.height,
  };
  latestBrowserReports.crossOriginIsolated = Boolean(window.crossOriginIsolated);
  latestBrowserReports.engine = bridgeEngine;
  // This capability belongs to the current JS/WASM pair. An older page or
  // binding can run the app, but cannot confirm a wheel command.
  latestBrowserReports.scrollMeasurement = Array.isArray(snap.scrollViewports) ? {
    version: 1,
    frame: snap.frameSeq,
    offsets: Object.fromEntries(snap.scrollViewports.map(v => [v.node, v.offset])),
  } : null;

  // Redux publishes during store construction, before the first Scene.
  // A timer or unrelated frame can flush between these two Worker messages.
  // Deliver the new snapshot with resetScene, never to the retiring generation.
  const insp = needSceneReset ? {} : pendingInspector;
  if (!needSceneReset) pendingInspector = Object.create(null);

  return {
    frame:frameSeqToSend,
    // Keep ownership with the exact packet, outside the bytes sent to the bridge.
    measurement: measuredInput && !resetScene && measuredInput.generation === snap.generation &&
      measuredInput.pageBootId === latestBrowserReports.pageBootId && latestPaintedRev === snap.sceneRevision
      ? { input: measuredInput, revision: snap.sceneRevision } : null,
    body:JSON.stringify({
      telemetrySeq:++telemetrySequence,
      resetScene,
      batchOps: batches,
      hostEvents,
      hostErrors,
      debuggerPause,
      debuggerCleared,
      boundsByNode: snap.boundsByNode || {},
      collapsedBounds: snap.collapsedBounds || {},
      focusedNode: snap.focusedNode ?? null,
      frameSeq: snap.frameSeq || latestFrameSeq,
      paintedRev: latestPaintedRev,
      sceneRev: Number(snap.sceneRevision ?? 0),
      motion: snap.motion || null,
      inspectorUpdates: insp,
      browserReports: latestBrowserReports,
    }),
  };
}

async function deliverTelemetry() {
  // Retain the exact bytes until acknowledgement. A dropped HTTP response
  // can otherwise either lose a mutation or apply it twice on retry.
  retryDelivery ??= prepareTelemetry();
  // A queued flush can start before the command resumes from pushTelemetryNow.
  // A retry starting after that command has closed cannot prove its receipt.
  const measurement = retryDelivery.measurement;
  const input = measurement?.input === measuredInput ? measuredInput : null;
  await controllerRequest("/bridge/telemetry", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: retryDelivery.body,
    signal:AbortSignal.timeout(3000),
  });
  lastSentFrameSeq = retryDelivery.frame;
  retryDelivery = null;
  retryDelay = 0;
  const reply = input?.reply;
  if (reply && reply.forInput === inputNumber && reply.revision === measurement.revision &&
      input.pageBootId === latestBrowserReports.pageBootId && reply.count < MAX_EXTRA_ACKS &&
      reply.last < lastSentFrameSeq && lastSentFrameSeq <= reply.frame) {
    reply.last = lastSentFrameSeq;
    reply.count++;
    performance.mark("cavetto.preview.input", { detail: {
      forInput: reply.forInput, pageBootId: input.pageBootId, generation: input.generation,
      revision: reply.revision, frame: lastSentFrameSeq,
    } });
  }
}

async function doPushTelemetryOnce(shouldRefresh) {
  const owner = controllerId;
  let refreshed = true;
  if (retryDelivery) {
    await deliverTelemetry();
    // Replaying the original bytes can satisfy a scheduled flush on its own.
    refreshed = !shouldRefresh || shouldRefresh();
  }
  if (refreshed) await deliverTelemetry();
  if (inspectorOpen && controllerId === owner) {
    refreshPreviewInspector().catch(() => {});
  }
  return refreshed;
}

async function pushTelemetryNow(shouldRefresh) {
  // A command only needs its own state published. A later animation frame
  // must not keep it waiting for an idle renderer. If a send is in progress,
  // wait for that send and join (or start) one covering our pending state.
  if (activeFlushPromise) {
    const refreshed = await activeFlushPromise;
    if (activeFlushPromise) return activeFlushPromise;
    // Joining a replay alone cannot satisfy an explicit refresh.
    if (refreshed && !hasPendingTelemetry()) return;
  }
  if (shouldRefresh && !shouldRefresh()) return;
  const run = doPushTelemetryOnce(shouldRefresh)
    .catch(error => {
      retryDelay = Math.min(3000, Math.max(250, 2 * retryDelay));
      // Replace any pre-failure frame timer with the normal retry delay.
      clearTimeout(telemetryTimer);
      telemetryTimer = null;
      throw error;
    })
    .finally(() => {
      activeFlushPromise = null;
      if (hasPendingTelemetry()) flushTelemetrySoon();
    });
  activeFlushPromise = run;
  return run;
}

// Private recording is armed only by an authenticated explicit lifecycle fence.
// Neither these batches nor their contents are added to ordinary telemetry.
let recordingCapture = null;
let recordingCaptureFailure = null;
let expectedRecordingCaptureId = null;

function failRecordingCapture(capture, reason) {
  if (!capture) return;
  capture.failure ||= reason;
  capture.accepting = false;
  capture.batches.length = 0;
  if (recordingCapture === capture) recordingCapture = null;
  recordingCaptureFailure = {id:capture.id, reason:capture.failure};
}

function recordingDelivery(actor, deliver, events) {
  const capture = recordingCapture?.accepting ? recordingCapture : null;
  if (!capture) return deliver();
  let slot = null;
  if (capture) {
    if (capture.batches.length >= 1024) failRecordingCapture(capture, "recording_batch_budget_exceeded");
    else { slot = {actor, events:null}; capture.batches.push(slot); }
  }
  let delivery;
  try { delivery = deliver(); } catch (error) { delivery = Promise.reject(error); }
  const task = Promise.resolve(delivery).then(result => {
    if (capture && slot && !capture.failure) {
      const delivered = events();
      // This is the serialized VM turn's after-revision, supplied only after
      // dispatch and #emit(turn). Renderer/GPU snapshots and input revisions
      // cannot substitute for this execution checkpoint.
      const afterRevision = result?.proof?.revision;
      if (!Number.isSafeInteger(afterRevision) || afterRevision < 1) {
        failRecordingCapture(capture, "recording_after_revision_unavailable");
      } else if (frameSnapshot().generation !== capture.generation) {
        failRecordingCapture(capture, "recording_generation_changed");
      } else if (delivered.length) {
        const encoded = JSON.stringify(delivered);
        const bytes = new TextEncoder().encode(encoded).length;
        if (delivered.length > 2048 || bytes > 1024 * 1024 ||
            capture.events + delivered.length > 4096 || capture.bytes + bytes > 4 * 1024 * 1024 - 131072) {
          failRecordingCapture(capture, "recording_input_budget_exceeded");
        } else {
          slot.events = JSON.parse(encoded);
          slot.expectedSceneRevision = afterRevision;
          capture.events += delivered.length; capture.bytes += bytes;
        }
      }
    }
    return result;
  }).catch(error => {
    if (capture) failRecordingCapture(capture, "recording_input_delivery_failed");
    throw error;
  });
  if (capture) {
    capture.pending.add(task);
    task.then(()=>capture.pending.delete(task),()=>capture.pending.delete(task));
  }
  return task;
}

async function recordingFence(payload) {
  const snapshot = frameSnapshot();
  if (payload.origin?.pageBootId !== latestBrowserReports.pageBootId ||
      payload.origin?.generation !== snapshot.generation ||
      !Number.isFinite(payload.dispatchUntilMs) || payload.dispatchUntilMs <= Date.now() ||
      typeof payload.recordingId !== "string" || expectedRecordingCaptureId !== payload.recordingId ||
      typeof payload.artifactDigest !== "string" || !/^[a-f0-9]{64}$/.test(payload.artifactDigest)) {
    failRecordingCapture(recordingCapture, "recording_fence_stale");
    throw Error("Recording fence is stale");
  }
  if (payload.action === "start") {
    if (recordingCapture) {
      failRecordingCapture(recordingCapture, "recording_start_identity_mismatch");
      throw Error("Recording capture is already active");
    }
    recordingCaptureFailure = null;
    recordingCapture = {id:payload.recordingId,artifactDigest:payload.artifactDigest,generation:snapshot.generation,accepting:true,
      batches:[],pending:new Set(),events:0,bytes:0,failure:null};
    return {recordingId:payload.recordingId,artifactDigest:payload.artifactDigest};
  }
  if (payload.action !== "stop") throw Error("Unknown recording fence");
  const capture = recordingCapture;
  if (!capture || capture.id !== payload.recordingId || capture.artifactDigest !== payload.artifactDigest) {
    failRecordingCapture(capture, "recording_stop_identity_mismatch");
    throw Error(recordingCaptureFailure?.reason || "Recording capture is not active");
  }
  capture.accepting = false;
  recordingCapture = null;
  await Promise.allSettled([...capture.pending]);
  if (capture.failure || frameSnapshot().generation !== capture.generation) {
    failRecordingCapture(capture, "recording_stop_incomplete");
    throw Error("Recording capture is incomplete");
  }
  const batches = capture.batches.filter(batch=>batch.events?.length);
  capture.batches = [];
  return {recordingId:capture.id,artifactDigest:capture.artifactDigest,failure:null,batches};
}

let activeWebInputCapture = null;

function previewHostOnEvents(eventsJson, localInput) {
  const cap = activeWebInputCapture;
  const inputFrame = latestFrameSeq;
  let evsList = [];
  try {
    const evs = JSON.parse(eventsJson);
    evsList = Array.isArray(evs) ? evs : evs ? [evs] : [];
  } catch (err) {
    localInput?.free();
    console.error("__cavettoWebHostOnEvents parse error:", err);
    return;
  }
  if (cap && evsList.length > 0) {
    // Synthetic CLI input always keeps the revision of its locator.
    localInput?.free();
    const first = evsList[0];
    if ((cap.routedNodeId === null || cap.routedNodeId === undefined) && first?.target_node_id !== null && first?.target_node_id !== undefined) {
      cap.routedNodeId = Number(first.target_node_id);
      cap.routedPublicId = first.public_id ?? null;
    }
    cap.listenerInvoked = true;
    // The Runtime already records the originating CLI operation. Do not
    // misclassify that synthetic input as an independent user action.
    cap.events.push(...evsList);
    return;
  }
  // Only this branch originates at Rune's DOM input sink. CLI dispatch and
  // replay never get a one-shot picker claim, even just after a real click.
  let gesture;
  try { gesture = localInput && fileGesture(evsList); }
  catch {
    localInput?.free();
    recordHostError({source:"host-input", message:"Could not prepare local input", timestampMs:Date.now()});
    return;
  }
  const p = Promise.resolve()
    .then(async () => {
      if (runtimeWorker && workerReady && evsList.length > 0) {
        // The trusted in-page coordinator resolves this handle only when
        // preceding keys have finished. The VM receives plain events.
        const owner = runtimeWorker;
        const resolveInput = localInput && (() => {
          if (!workerReady || runtimeWorker !== owner) throw new Error("Preview Worker retired");
          evsList = JSON.parse(localInput.resolve());
          return evsList;
        });
        await recordingDelivery("user", () =>
          callWorker("dispatch_events", { events: evsList, resolveInput, gesture }, 10000), () => evsList);
        // Keep text, values, key names and pointer coordinates out of evidence.
        for (const { event_id, event_type, public_id, scene_revision } of evsList) {
          pendingHostEvents.push({ event_id, event_type, public_id, scene_revision, inputFrame });
        }
      }
      flushTelemetrySoon();
    })
    .catch((err) => {
      recordHostError({source:"host-input", message:String(err), timestampMs:Date.now()});
    })
    .finally(() => localInput?.free());
  if (cap) {
    cap.promises.push(p);
  }
}

// Reading complete render statistics may also sample GPU memory. Only do it
// when the developer opens the panel, outside Rune's frame callback.
let renderInfoQueued = false;
function updateRenderInfo() {
  const panel = document.getElementById("cavetto-hud-panel");
  if (renderInfoQueued || !panel?.classList.contains("open")) return;
  renderInfoQueued = true;
  queueMicrotask(() => {
    renderInfoQueued = false;
    const note = document.getElementById("cavetto-hud-render-info");
    if (!note || !panel.classList.contains("open")) return;
    updateMailboxUsage();
    const messages = [];
    if (activeRenderer() === "cpu") {
      if (latestBrowserReports.gpuFallback) messages.push("WebGPU is unavailable. This preview uses the CPU.");
      try {
        const stats = JSON.parse(cavetto_web_render_stats());
        const path = stats.render_path;
        if (stats.drawn_frames === latestFrameSeq && stats.revision === latestPaintedRev && path?.renderer === "cpu") {
          const blur = path.omitted_content_blurs;
          const transforms = path.adapted_transforms;
          if (blur > 0) messages.push(`Content blur was skipped on ${blur} ${blur === 1 ? "layer" : "layers"}.`);
          if (transforms > 0) messages.push(`The CPU adapted ${transforms} ${transforms === 1 ? "transform" : "transforms"}.`);
        }
      } catch {
        messages.push("Frame details are unavailable.");
      }
    }
    const text = messages.join(" ");
    if (note.textContent !== text) note.textContent = text;
    note.hidden = !text;
  });
}

const MIB = 1024 * 1024;
const mailboxBytes = new Intl.NumberFormat("en-US");
function updateMailboxUsage() {
  const label = document.getElementById("cavetto-hud-mailbox-usage");
  if (!label || !runtimeWorker || !document.getElementById("cavetto-hud-panel")?.classList.contains("open")) return;
  const {reservedBytes, peakBytes, limitBytes} = runtimeWorker.mailboxUsage;
  const limit = limitBytes === Number.MAX_SAFE_INTEGER ? "Default" : (limitBytes / MIB) + " MiB";
  const text = limit + " · " + mailboxBytes.format(reservedBytes) + " bytes reserved\n" +
    mailboxBytes.format(peakBytes) + " bytes peak";
  if (label.textContent !== text) label.textContent = text;
}

// The watcher can reject a save while the running Worker is still healthy.
// Keep its status separate from VM errors and the pause indicator.
/** @param {unknown} stage */
function updateWatchFeedback(stage) {
  const badge = document.getElementById("cavetto-hud-watch");
  const help = document.getElementById("cavetto-hud-watch-help");
  if (!badge || !help) return;
  const label = stage === "build" ? " · Build failed" : stage === "reload" ? " · Reload failed" : "";
  if (badge.textContent === label) return;
  badge.textContent = label;
  badge.hidden = !label;
  // Match the SDK terminal's Web Preview address without copying query or fragment data.
  const terminal = `the terminal for ${window.location.origin}/`;
  help.textContent = stage === "build"
    ? `Still showing the previous build. Check ${terminal} and fix the error before saving again.`
    : label ? `The last save could not reload automatically. Check ${terminal} and save again.` : "";
  help.hidden = !label;
}

function updatePreviewHud(snapOverride = null) {
  try {
    const snap = snapOverride || frameSnapshot();
    const rev = snap.sceneRevision ?? 0;
    const frame = snap.frameSeq ?? latestFrameSeq;
    const gen = window.__CAVETTO_PREVIEW_GEN__ || "gen-1";
    const statusTag = allHostErrors.length > 0 ? "ERROR" : latestActivePause ? "PAUSED" : bridgeEngine;
    const pathEl = document.getElementById("cavetto-hud-path");
    const detailsEl = document.getElementById("cavetto-hud-details");
    const renderer = activeRenderer();
    const path = renderer === "cpu" ? " · CPU" : renderer === "webgpu" ? " · WebGPU" : "";
    if (pathEl && pathEl.textContent !== path) pathEl.textContent = path;
    if (detailsEl) detailsEl.textContent = ` · ${statusTag} · ${gen} · rev ${rev} · f${frame}`;
    const dotEl = document.getElementById("cavetto-hud-dot");
    if (dotEl) {
      dotEl.classList.toggle("paused", Boolean(latestActivePause));
      dotEl.classList.toggle("error", allHostErrors.length > 0 && !latestActivePause);
    }
    const genEl = document.getElementById("cavetto-hud-gen");
    if (genEl) genEl.textContent = gen;
    const rendererEl = document.getElementById("cavetto-hud-renderer");
    if (rendererEl) rendererEl.textContent = renderer ? (renderer === "cpu" ? "Rune · CPU" : "Rune · WebGPU") : "Waiting for frame";
    updateRenderInfo();
    const revEl = document.getElementById("cavetto-hud-rev");
    if (revEl) revEl.textContent = String(rev);
    const frameEl = document.getElementById("cavetto-hud-frame");
    if (frameEl) frameEl.textContent = String(frame);
  } catch (_e) {}
}

// GCP id is the public name. Geometry is keyed by the numeric scene id in
// the revision-scoped GCP instanceId, even for mounted provider surfaces.
function inspectorNodeId(node, revision) {
  const match = /^scene:(\d+):rev:(\d+)$/.exec(node?.instanceId);
  if (!match || Number(match[2]) !== revision) return null;
  const id = Number(match[1]);
  return Number.isSafeInteger(id) ? id : null;
}

function collectNodes(node, revision) {
  if (!node) return;
  const id = inspectorNodeId(node, revision);
  if (id !== null) inspectorNodes.set(id, node);
  for (const child of node.children || []) collectNodes(child, revision);
}

function clearInspectorSource() {
  sourceRequest?.abort();
  sourceRequest = null;
  const panel = document.getElementById("cavetto-insp-source");
  if (!panel) return;
  panel.hidden = true;
  panel.replaceChildren();
}

/** Query the mounted owner on selection only. Polling the scene never needs a source query.
 * @param {number} nodeId
 * @param {{generationId: string, sceneRevision: number}} snapshot
 */
async function showInspectorSource(nodeId, {generationId, sceneRevision}) {
  const panel = document.getElementById("cavetto-insp-source");
  if (!panel) return;
  const request = sourceRequest = new AbortController();
  panel.textContent = "Locating source…";
  panel.hidden = false;
  try {
    const response = await previewRequest("/bridge/project/inspect-source", {
      method: "POST",
      headers: {"Content-Type": "application/json"},
      body: JSON.stringify({nodeId, generationId, sceneRevision, pageBootId: latestBrowserReports.pageBootId}),
      signal: request.signal,
    });
    if (!response.ok) throw new Error(`Source HTTP ${response.status}`);
    const data = await response.json();
    if (sourceRequest !== request) return;
    const frame = frameSnapshot();
    if (generationId !== `gen-${frame.generation}` || sceneRevision !== frame.sceneRevision ||
        sceneRevision !== latestPaintedRev) {
      clearInspectorSource();
      return;
    }
    if (data.status !== "resolved") {
      panel.textContent = data.status === "stale" ? "Scene changed. Select the node again." : "Source unavailable";
      return;
    }
    panel.textContent = `Source · ${data.revision}`;
    const location = document.createElement("code");
    location.textContent = `${data.path}:${data.line}`;
    panel.appendChild(location);
  } catch (error) {
    if (sourceRequest === request) panel.textContent = "Source lookup failed. Select the node again.";
  } finally {
    if (sourceRequest === request) sourceRequest = null;
  }
}

function clearInspector() {
  clearInspectorSource();
  hoveredNodeId = selectedNodeId = latestInspectorData = null;
  collapsedNodeIds.clear();
  inspectorNodes.clear();
  updateBoundsOverlay();
}

function updateBoundsOverlay() {
  const overlay = document.getElementById("cavetto-bounds-overlay");
  const label = document.getElementById("cavetto-bounds-label");
  if (!overlay || !label) return;
  const targetId = selectedNodeId ?? hoveredNodeId;
  if ((targetId === null || targetId === undefined) || !latestInspectorData) {
    overlay.style.display = "none";
    return;
  }
  const rectMap = latestInspectorData.boundsByNode || {};
  const b = rectMap[String(targetId)];
  const canvas = inputCanvas();
  if (!b || !canvas) {
    overlay.style.display = "none";
    return;
  }
  const crect = canvas.getBoundingClientRect();
  overlay.style.display = "block";
  overlay.classList.toggle("selected", (selectedNodeId !== null && selectedNodeId !== undefined) && targetId === selectedNodeId);
  overlay.style.left = `${crect.left + Number(b.x || 0)}px`;
  overlay.style.top = `${crect.top + Number(b.y || 0)}px`;
  overlay.style.width = `${Math.max(2, Number(b.width || 0))}px`;
  overlay.style.height = `${Math.max(2, Number(b.height || 0))}px`;

  const node = inspectorNodes.get(targetId);
  const idTag = node?.id ? `#${node.id}` : `node:${targetId}`;
  const roleTag = node?.role || node?.kind || "node";
  label.textContent = `${idTag} · ${roleTag} · [${Math.round(b.x)},${Math.round(b.y)} ${Math.round(b.width)}×${Math.round(b.height)}]`;
}

function renderInspectorTreeNode(node, depth, container) {
  if (!node) return;
  const sid = inspectorNodeId(node, latestInspectorData.sceneRevision);
  if (sid === null) return;
  const children = Array.isArray(node.children) ? node.children : [];
  const collapsed = collapsedNodeIds.has(sid);

  const row = document.createElement("button");
  row.type = "button";
  row.dataset.nodeId = String(sid);
  row.className = "cavetto-tree-row";
  row.setAttribute("aria-pressed", String(selectedNodeId === sid));
  if (children.length) row.setAttribute("aria-expanded", String(!collapsed));
  if (selectedNodeId === sid) row.classList.add("selected");
  row.style.paddingLeft = `${depth * 12 + 4}px`;

  const caret = children.length > 0 ? (collapsed ? "▶ " : "▼ ") : "· ";
  const idPart = node.id ? `#${node.id}` : `@${sid}`;
  const rolePart = node.role || node.kind || "element";
  const textPart = node.name || node.text || node.value ? ` "${String(node.name || node.text || node.value).slice(0, 28)}"` : "";
  row.textContent = `${caret}<${rolePart}> ${idPart}${textPart}`;

  row.addEventListener("mouseenter", () => {
    hoveredNodeId = sid;
    updateBoundsOverlay();
  });
  row.addEventListener("mouseleave", () => {
    if (hoveredNodeId === sid) {
      hoveredNodeId = null;
      updateBoundsOverlay();
    }
  });
  row.addEventListener("click", () => {
    if (children.length > 0 && selectedNodeId === sid) {
      if (collapsed) collapsedNodeIds.delete(sid);
      else collapsedNodeIds.add(sid);
    }
    selectedNodeId = !children.length && selectedNodeId === sid ? null : sid;
    updateBoundsOverlay();
    renderInspectorBody();
  });
  container.appendChild(row);

  if (!collapsed) {
    for (const c of children) {
      renderInspectorTreeNode(c, depth + 1, container);
    }
  }
}

function renderInspectorBody() {
  clearInspectorSource();
  const body = document.getElementById("cavetto-insp-body");
  if (!body) return;
  const focusedId = body.contains(document.activeElement) ? document.activeElement.dataset.nodeId : null;
  const scroll = body.scrollTop;
  body.replaceChildren();
  const data = latestInspectorData;
  if (!data) {
    const empty = document.createElement("div");
    empty.className = "cavetto-insp-card";
    empty.textContent = "Loading /bridge/preview-inspector snapshot...";
    body.appendChild(empty);
    return;
  }

  if (inspectorTab === "tree") {
    const root = data.gcp?.root;
    if (!root) {
      const card = document.createElement("div");
      card.className = "cavetto-insp-card";
      card.textContent = "No GCP scene root committed yet.";
      body.appendChild(card);
      return;
    }
    const treeWrap = document.createElement("div");
    renderInspectorTreeNode(root, 0, treeWrap);
    body.appendChild(treeWrap);

    if (selectedNodeId !== null && selectedNodeId !== undefined && inspectorNodes.has(selectedNodeId)) {
      if (data.projectSource) void showInspectorSource(selectedNodeId, data);
      const sel = inspectorNodes.get(selectedNodeId);
      const card = document.createElement("div");
      card.className = "cavetto-insp-card";
      card.textContent = JSON.stringify(
        {
          scene_node_id: selectedNodeId,
          id: sel.id,
          role: sel.role,
          name: sel.name,
          value: sel.value,
          bounds: sel.bounds,
          states: sel.states,
          actions: sel.actions,
        },
        null,
        2
      );
      body.appendChild(card);
    }
    body.scrollTop = scroll;
    if (focusedId) {
      treeWrap.querySelector(`[data-node-id="${focusedId}"]`)?.focus({preventScroll:true});
    }
    return;
  }

  if (inspectorTab === "trace") {
    const diagCard = document.createElement("div");
    diagCard.className = "cavetto-insp-card";
    const diags = data.diagnostics || [];
    diagCard.textContent =
      `Diagnostics (${diags.length}):\n` +
      (diags.length === 0 ? "(none)" : diags.map((d) => `[${d.severity}] ${d.code}: ${d.message}`).join("\n"));
    body.appendChild(diagCard);

    const traceCard = document.createElement("div");
    traceCard.className = "cavetto-insp-card";
    const events = (data.traceEvents || []).slice(-25).reverse();
    traceCard.textContent =
      `Trace Events (latest ${events.length}):\n` +
      (events.length === 0
        ? "(none recorded yet)"
        : events
            .map((e) => `${e.event_name || e.eventName || "event"} · op=${e.operation_id || e.operationId || "-"} · ${e.summary || ""}`)
            .join("\n"));
    body.appendChild(traceCard);
    return;
  }

  // "state" tab (read-only engine status, inspectorModules, activePause callstack, hostErrors)
  const statusCard = document.createElement("div");
  statusCard.className = "cavetto-insp-card";
  statusCard.textContent = JSON.stringify(
    {
      readOnly: true,
      engine: data.engine,
      crossOriginIsolated: data.crossOriginIsolated,
      generationId: data.generationId,
      sceneRevision: data.sceneRevision,
      frameSeq: data.frameSeq,
      nodeCount: data.nodeCount,
    },
    null,
    2
  );
  body.appendChild(statusCard);

  const pauseCard = document.createElement("div");
  pauseCard.className = "cavetto-insp-card";
  pauseCard.textContent =
    "Debugger Pause (Read-Only · Control via `cavetto-dev debug` CLI):\n" +
    (data.activePause ? JSON.stringify(data.activePause, null, 2) : "Running (not paused)");
  body.appendChild(pauseCard);

  const inspCard = document.createElement("div");
  inspCard.className = "cavetto-insp-card";
  inspCard.textContent =
    `Inspector Modules (${(data.inspectorModules || []).length}, redacted):\n` +
    JSON.stringify(data.inspectorModules || [], null, 2);
  body.appendChild(inspCard);

  const motionCard = document.createElement("div");
  motionCard.className = "cavetto-insp-card";
  const mSnap = data.motion || {};
  motionCard.textContent =
    "Motion Domain (Read-Only · Control via `cavetto-dev motion` / `clock`):\n" +
    JSON.stringify(
      {
        clockMode: mSnap.clock_mode || "live_debug",
        reduceMotion: Boolean(mSnap.reduce_motion_enabled),
        activeTrackCount: mSnap.active_track_count ?? 0,
        tracks: (mSnap.tracks || []).map((t) => ({
          id: t.track_id,
          el: t.element_id,
          ch: t.channel,
          model: t.model,
          state: t.state,
          cap: t.capability?.status || t.capability,
        })),
        sessions: (mSnap.sessions || []).map((s) => ({
          sharedId: s.shared_id,
          status: s.status,
          proxy: s.proxy_kind,
          progress: s.progress,
        })),
        diagnosticsCount: (mSnap.diagnostics || []).length,
      },
      null,
      2
    );
  body.appendChild(motionCard);

  const reduxMods = (data.inspectorModules || []).filter((m) =>
    String(m?.summary?.module_id || "").startsWith("redux:")
  );
  const reduxCard = document.createElement("div");
  reduxCard.className = "cavetto-insp-card";
  reduxCard.textContent =
    `Redux Store Adapter (Read-Only · Redacted · ${reduxMods.length}):\n` +
    (reduxMods.length ? JSON.stringify(reduxMods, null, 2) : "(no Redux stores registered)");
  body.appendChild(reduxCard);

  const ivCard = document.createElement("div");
  ivCard.className = "cavetto-insp-card";
  ivCard.textContent =
    `Runtime Interventions (Read-Only · ${(data.interventions || []).length}):\n` +
    ((data.interventions || []).length ? JSON.stringify(data.interventions, null, 2) : "(none)");
  body.appendChild(ivCard);

  const recCard = document.createElement("div");
  recCard.className = "cavetto-insp-card";
  recCard.textContent =
    `Recording & Time-Travel Replay (Read-Only · rec=${(data.recordings || []).length}, replay=${(data.replays || []).length}):\n` +
    JSON.stringify({ recordings: data.recordings || [], replays: data.replays || [] }, null, 2);
  body.appendChild(recCard);

  const covCard = document.createElement("div");
  covCard.className = "cavetto-insp-card";
  covCard.textContent =
    `Test Runs & Coverage Ledger (Read-Only · runs=${(data.testRuns || []).length}, cov=${(data.coverage || []).length}):\n` +
    JSON.stringify({ testRuns: data.testRuns || [], coverage: data.coverage || [] }, null, 2);
  body.appendChild(covCard);

  const errCard = document.createElement("div");
  errCard.className = "cavetto-insp-card";
  errCard.textContent =
    `Host Errors (${(data.hostErrors || []).length}):\n` +
    ((data.hostErrors || []).length ? JSON.stringify(data.hostErrors, null, 2) : "(none)");
  body.appendChild(errCard);
}

async function refreshPreviewInspector() {
  if (!inspectorOpen || inspectorRequest) return;
  const request = inspectorRequest = new AbortController();
  try {
    const response = await previewRequest("/bridge/preview-inspector", {signal:request.signal,cache:"no-store"});
    if (!response.ok) throw new Error(`Inspector HTTP ${response.status}`);
    const data = await response.json();
    if (!inspectorOpen || request.signal.aborted) return;
    const changed = data.generationId !== latestInspectorData?.generationId ||
                    data.sceneRevision !== latestInspectorData?.sceneRevision;
    if (changed) {
      clearInspector();
      collectNodes(data.gcp?.root, data.sceneRevision);
    }
    latestInspectorData = data;
    if (Array.isArray(data.hostErrors)) allHostErrors = data.hostErrors;
    updateBoundsOverlay();
    if (changed || inspectorTab !== "tree") renderInspectorBody();
  } catch (error) {
    if (!request.signal.aborted) {
      clearInspector();
      document.getElementById("cavetto-insp-body").textContent = `Inspector unavailable. Retrying… ${error.message}`;
    }
  } finally {
    if (inspectorRequest === request) inspectorRequest = null;
  }
}

async function populateDynamicBundles(signal) {
  const sel = document.getElementById("cavetto-hud-bundle");
  if (!sel) return;
  try {
    const r = await fetch("/bridge/bundles", {signal});
    if (!r.ok) return;
    const info = await r.json();
    if (signal.aborted) return;
    const list = info.bundles || [];
    sel.innerHTML = "";
    for (const item of list) {
      const opt = document.createElement("option");
      opt.value = item.path;
      opt.textContent = item.label;
      sel.appendChild(opt);
    }
    const desired = requestedBundle || info.defaultBundle;
    // The menu lists debug artifacts. A running release/dev bundle may not
    // be in that list, but a reload must keep the current app and profile.
    if (desired) {
      const listed = list.some(item => item.path === desired);
      if (!listed) {
        sel.add(new Option(desired.split("/").pop(), desired));
      }
      sel.value = desired;
      activeBundlePath = desired;
      return listed;
    }
  } catch (err) {
    if (!signal.aborted) console.warn("populateDynamicBundles failed:", err);
  }
}

function initPreviewHud() {
  const pill = document.getElementById("cavetto-hud-pill");
  const panel = document.getElementById("cavetto-hud-panel");
  const inspBtn = document.getElementById("cavetto-hud-inspector-btn");
  const drawer = document.getElementById("cavetto-inspector-drawer");
  const bundleSel = document.getElementById("cavetto-hud-bundle");
  const reloadBtn = document.getElementById("cavetto-hud-reload");
  const capBtn = document.getElementById("cavetto-hud-capture");
  const errDismiss = document.getElementById("cavetto-host-error-dismiss");
  const errBanner = document.getElementById("cavetto-host-error-banner");
  const mailboxLimit = document.getElementById("cavetto-hud-mailbox-limit");
  const applyLimit = document.getElementById("cavetto-hud-mailbox-apply");
  if (mailboxLimit && applyLimit) {
    // This is local to the active Preview page. Reload still goes through
    // the control lease, and no command or application can set the limit.
    applyLimit.addEventListener("click", event => {
      if (!event.isTrusted || self !== top || previewHud.inert || !workerReady) return;
      const value = mailboxLimit.value;
      const bytes = value === "" ? Number.MAX_SAFE_INTEGER : Number(value) * MIB;
      if (!mailboxLimit.validity.valid || !Number.isSafeInteger(bytes)) {
        mailboxLimit.setCustomValidity("Enter a whole number of MiB or clear the field.");
        mailboxLimit.reportValidity();
        return;
      }
      runtimeWorker.setMailboxLimit(bytes);
      updateMailboxUsage();
    });
    mailboxLimit.addEventListener("input", () => mailboxLimit.setCustomValidity(""));
  }

  if (errDismiss && errBanner) {
    errDismiss.addEventListener("click", () => errBanner.classList.remove("visible"));
  }
  if (pill && panel) {
    pill.addEventListener("click", () => {
      const visible = panel.classList.toggle("open");
      pill.setAttribute("aria-expanded", String(visible));
      if (visible && inspectorOpen) inspBtn?.click();
      if (visible) updateRenderInfo();
    });
  }
  if (inspBtn && drawer) {
    inspBtn.addEventListener("click", () => {
      inspectorOpen = !inspectorOpen;
      inspBtn.setAttribute("aria-expanded", String(inspectorOpen));
      if (inspectorOpen && panel?.classList.contains("open")) pill?.click();
      drawer.classList.toggle("open", inspectorOpen);
      inspBtn.classList.toggle("active", inspectorOpen);
      if (inspectorOpen) {
        renderInspectorBody();
        refreshPreviewInspector().catch(() => {});
        if (!inspectorTimer) {
          inspectorTimer = setInterval(() => {
            if (inspectorOpen) refreshPreviewInspector().catch(() => {});
          }, 450);
        }
      } else {
        clearInterval(inspectorTimer);
        inspectorTimer = null;
        inspectorRequest?.abort();
        inspectorRequest = null;
        clearInspector();
        document.getElementById("cavetto-insp-body").replaceChildren();
      }
    });
  }
  document.addEventListener("keydown", event => {
    if (event.key !== "Escape" || activeWebInputCapture) return;
    const control = panel?.classList.contains("open") ? pill : inspectorOpen ? inspBtn : null;
    if (control) {
      event.preventDefault();
      event.stopPropagation();
      control.click();
      control.focus();
    }
  }, {capture:true});
  document.querySelectorAll(".cavetto-insp-tab").forEach((btn) => {
    btn.addEventListener("click", () => {
      inspectorTab = btn.getAttribute("data-tab") || "tree";
      document.querySelectorAll(".cavetto-insp-tab").forEach((b) => {
        b.classList.toggle("active", b === btn);
        b.setAttribute("aria-pressed", String(b === btn));
      });
      renderInspectorBody();
    });
  });

  if (bundleSel) {
    bundleSel.addEventListener("change", () => {
      const nextUrl = new URL(window.location.href);
      nextUrl.searchParams.set("bundle", bundleSel.value);
      window.location.href = nextUrl.toString();
    });
  }
  if (reloadBtn) {
    reloadBtn.addEventListener("click", async () => {
      // Native disabled blurs the button. Keep keyboard focus and ignore repeat activations.
      if (reloadBtn.getAttribute("aria-disabled") === "true") return;
      reloadBtn.setAttribute("aria-disabled", "true");
      try {
        const response = await previewRequest("/bridge/reload", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: "{}",
        });
        const result = await response.json();
        if (result.error?.code === "LEASE_CONFLICT") {
          throw Error("Another controller holds the lease. Wait for it to expire and try Reload again.");
        }
        if (!result.ok) throw Error(result.error?.message || result.message || "Reload failed");
      } catch (error) {
        showHostErrorBanner(String(error), "reload");
      } finally {
        reloadBtn.removeAttribute("aria-disabled");
      }
    });
  }
  if (capBtn) {
    capBtn.addEventListener("click", async () => {
      capBtn.disabled = true;
      try {
        const b64 = await captureCanvasPngBase64();
        const a = document.createElement("a");
        a.href = `data:image/png;base64,${b64}`;
        a.download = `cavetto-web-frame-${latestFrameSeq}.png`;
        a.click();
      } catch (error) {
        showHostErrorBanner(String(error));
      } finally {
        capBtn.disabled = false;
      }
    });
  }

  // Passive canvas hover hit-testing for BoundsRect overlay (does not intercept clicks)
  document.addEventListener("mousemove", (ev) => {
    if (!inspectorOpen || (selectedNodeId !== null && selectedNodeId !== undefined) || !latestInspectorData?.boundsByNode) return;
    const canvas = inputCanvas();
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    const x = ev.clientX - rect.left;
    const y = ev.clientY - rect.top;
    if (ev.target !== canvas) return;
    if (x < 0 || y < 0 || x > rect.width || y > rect.height) {
      if (hoveredNodeId !== null && hoveredNodeId !== undefined) {
        hoveredNodeId = null;
        updateBoundsOverlay();
      }
      return;
    }
    let bestId = null;
    let bestArea = Infinity;
    for (const [k, b] of Object.entries(latestInspectorData.boundsByNode)) {
      const bx = Number(b.x || 0);
      const by = Number(b.y || 0);
      const bw = Number(b.width || 0);
      const bh = Number(b.height || 0);
      if (x >= bx && x <= bx + bw && y >= by && y <= by + bh) {
        const area = bw * bh;
        if (area <= bestArea) {
          bestArea = area;
          bestId = Number(k);
        }
      }
    }
    if (hoveredNodeId !== bestId) {
      hoveredNodeId = bestId;
      updateBoundsOverlay();
    }
  });
}

let captureSequence = 0;
let capturePending = null;

// Rune returns the real CPU or WebGPU frame. The borrowed WASM slice only
// survives this callback. Copy it once and encode after Rune regains control.
function previewHostOnCapture(id, width, height, scale, rgba, error) {
  const current = capturePending;
  if (!current || current.id !== id) return;
  try {
    if (error) throw Error(error);
    if (!width || !height || width * height > 16_777_216 || rgba.length !== width * height * 4 ||
        !Number.isFinite(scale) || scale <= 0) throw Error("Invalid or excessive Rune capture size");
    const options = current.options;
    if ((options.width != null && Math.round(options.width * scale) !== width) ||
        (options.height != null && Math.round(options.height * scale) !== height) ||
        (options.scaleFactor != null && Math.abs(options.scaleFactor - scale) > 1e-5)) {
      throw Error("UNSUPPORTED_CAPABILITY: Web capture reads the live canvas at its current size and scale");
    }
    current.resolve(new ImageData(new Uint8ClampedArray(rgba), width, height));
  } catch (cause) {
    current.reject(cause);
  }
}

async function captureCanvasPngBase64(options = {}) {
  if (capturePending) throw Error("A frame capture is already in progress");
  const canvas = inputCanvas();
  if (!canvas?.width || !canvas?.height || canvas.width * canvas.height > 16_777_216) {
    throw Error("Missing or excessive Rune canvas size");
  }
  const id = captureSequence = (captureSequence + 1) >>> 0;
  let timeout;
  try {
    const pixels = await new Promise((resolve, reject) => {
      capturePending = {id, options, resolve, reject};
      timeout = setTimeout(() => reject(Error("Timed out reading the Rune frame")), 3800);
      cavetto_web_capture_frame(id);
    });
    const copy = document.createElement("canvas");
    copy.width = pixels.width;
    copy.height = pixels.height;
    const ctx = copy.getContext("2d");
    if (!ctx) throw Error("PNG encoding is unavailable");
    ctx.putImageData(pixels, 0, 0);
    const url = copy.toDataURL("image/png");
    const prefix = "data:image/png;base64,";
    if (!url.startsWith(prefix)) throw Error("PNG encoding failed");
    if (url.length >= 31 * 1024 * 1024) throw Error("PNG exceeds the Preview bridge size limit");
    return url.slice(prefix.length);
  } finally {
    clearTimeout(timeout);
    capturePending = null;
  }
}

const startupPanel = document.getElementById("cavetto-startup");
const startupStatus = document.getElementById("cavetto-startup-status");
const previewHud = document.getElementById("cavetto-preview-hud");
let startupFailed = false;

function previewHostOnFrame(frameSeq, rev, visible) {
  if (startupFailed) return;
  latestFrameSeq = Number(frameSeq);
  latestPaintedRev = Number(rev || 0);
  if (inspectorOpen && latestInspectorData && latestInspectorData.sceneRevision !== latestPaintedRev) {
    clearInspector();
    renderInspectorBody();
  }
  latestFrameAt = performance.now();
  // The first draw can precede the dispatch acknowledgement. An animation
  // drawing the same revision again must not overwrite that observation.
  const commit = measuredInput?.commit;
  if (visible && commit?.revision === latestPaintedRev && commit.frame === undefined) {
    commit.frame = latestFrameSeq;
    commit.draw = latestFrameAt;
  }
  // A media plane needs the same revision and clip as the painted canvas.
  // Run after Rune releases the drawing borrow, before the browser composes.
  if (runtimeWorker) queueMicrotask(() => runtimeWorker.mediaFrame());
  // Leave Rune's draw callback before reading its snapshot. Resolve in the
  // same event-loop turn, ahead of background throttling and slow timers.
  if (frameWaiters.size) queueMicrotask(() => {
    for (const inspect of frameWaiters) inspect();
  });
  // Cold-start frame timing: performance.now() is measured from navigationStart,
  // so this covers wasm fetch, SpiderMonkey worker boot and the first painted frame.
  if (latestBrowserReports.firstFrameMs == null && visible && latestPaintedRev >= 1 && latestFrameSeq >= 1) {
    startupPanel.hidden = true;
    latestBrowserReports.firstFrameMs = Math.round(performance.now() * 1000) / 1000;
    latestBrowserReports.firstFrameAtIso = new Date().toISOString();
    latestBrowserReports.firstContentFrame = {
      frameSeq:latestFrameSeq, revision:latestPaintedRev, renderer:activeRenderer(),
    };
  }
  latestBrowserReports.framesPainted = (latestBrowserReports.framesPainted || 0) + 1;
  updatePreviewHud({sceneRevision:latestPaintedRev, frameSeq:latestFrameSeq});
  flushTelemetrySoon();
}

function callWorker(type, payload = {}, timeoutMs = 10000) {
  return new Promise((resolve, reject) => {
    if (!runtimeWorker) {
      reject(new Error("WASM Worker not initialized"));
      return;
    }
    const id = `wcmd-${workerCmdSeq++}`;
    const timer = setTimeout(() => {
      workerWaiters.delete(id);
      reject(new Error(`Timed out waiting for Runtime Worker '${type}'`));
    }, timeoutMs);
    workerWaiters.set(id, { resolve, reject, timer, owner:runtimeWorker });
    try {
      runtimeWorker.postMessage({ type, id, ...payload, expiresAt:performance.now() + timeoutMs });
    } catch (error) {
      clearTimeout(timer);
      workerWaiters.delete(id);
      reject(error);
    }
  });
}

function handleCapabilityCallFromWorker(reqJson) {
  Promise.resolve()
    .then(async () => {
      const req = JSON.parse(reqJson || "{}");
      const out = await Promise.resolve(
        window.__cavettoCapabilityCall(
          req.capabilityId || req.capId || "",
          req.action || "invoke",
          req.args || req.payload || {}
        )
      );
      return JSON.stringify(out ?? {});
    })
    .catch((err) => JSON.stringify({ status: "error", error: String(err) }))
    .then((jsonText) => {
      const encoded = textEncoder.encode(jsonText);
      const maxBytes = sharedBuffer.byteLength - 4096;
      const slice = encoded.subarray(0, maxBytes);
      sharedU8.set(slice, 4096);
      Atomics.store(ctrlI32, 3, slice.length);
      Atomics.store(ctrlI32, 2, 1);
      Atomics.notify(ctrlI32, 2, 1);
    });
}

function bootWorker(bundleUrl, candidate, deadline, signal) {
  if (!window.crossOriginIsolated || typeof SharedArrayBuffer !== "function") {
    const msg = "CrossOriginIsolated + SharedArrayBuffer required (COOP/COEP headers missing)";
    showHostErrorBanner(msg);
    return Promise.reject(new Error(msg));
  }

  sharedBuffer = new SharedArrayBuffer(65536);
  ctrlI32 = new Int32Array(sharedBuffer, 0, 8);
  sharedU8 = new Uint8Array(sharedBuffer);
  runtimeWorker = new SpiderMonkeyWorker((batches, reset) => {
    signal.throwIfAborted();
    if (!workerReady && deadline != null && performance.now() >= deadline) {
      throw new Error("Preview initialization timed out");
    }
    cavetto_web_validate_batches(JSON.stringify(batches), reset);
  }, {
    supported:Array.isArray(frameSnapshot().mediaSlots),
    captions:runeHost.CavettoCaptions,
    report(info) {
      if (signal.aborted) return;
      latestBrowserReports.videoPlayback = info;
      dirtyBrowserReports = true;
    },
    frame:() => ({snapshot:frameSnapshot(), canvas:inputCanvas()?.getBoundingClientRect()}),
  });

  const owner = runtimeWorker;
  return new Promise((resolveReady, rejectReady) => {
    let settledReady = false;
    signal.addEventListener("abort", () => {
      if (runtimeWorker === owner) workerReady = false;
      // No more replies from this preview. Let each delivery release its
      // LocalInput in finally, without waiting for the command timeout.
      for (const [id, waiter] of workerWaiters) {
        if (waiter.owner !== owner) continue;
        workerWaiters.delete(id);
        clearTimeout(waiter.timer);
        waiter.reject(signal.reason);
      }
      rejectReady(signal.reason);
      owner.closePreview?.();
    }, {once:true});
    runtimeWorker.onerror = (err) => {
      if (signal.aborted) return;
      const msg = settledReady
        ? err?.message || "Runtime Worker crashed"
        : "Could not start the SpiderMonkey Worker. Check the local preview host and application bundle." +
          (err?.message ? " " + workerStartupDetail(err.message) : "");
      recordHostError({source:"worker-onerror", message:msg, timestampMs:Date.now()});
      if (!settledReady) {
        settledReady = true;
        rejectReady(new Error(msg));
      }
    };

    runtimeWorker.onmessage = (ev) => {
      if (signal.aborted) return;
      const msg = ev.data || {};
      if (msg.type === "ready") {
        workerReady = true;
        if (!settledReady) {
          settledReady = true;
          resolveReady(msg);
        }
        return;
      }

      if (msg.type === "emit" || msg.type === "emit_binary") {
        const rawStr = msg.type === "emit_binary"
          ? textDecoder.decode(new Uint8Array(msg.bytes || []))
          : typeof msg.batchJson === "string" ? msg.batchJson : JSON.stringify(msg.batchJson);
        // Mirror only a successful Rune commit. A rejected candidate must
        // not advance the CLI's revision or produce a successful receipt.
        const start = measuredInput && performance.now();
        const receipt = cavetto_web_commit_batch(rawStr);
        if (measuredInput) {
          const end = performance.now();
          try {
            const result = JSON.parse(receipt);
            measuredInput.commit = result?.ok === true ? { start, end, revision: result.sceneRevision } : null;
          } catch {
            // A binding without a usable receipt cannot supply commit timing.
            measuredInput.commit = null;
          }
        }
        bridgeBatchQueue.push(JSON.parse(rawStr));
        requestAnimationFrame(() => flushTelemetrySoon());
        return;
      }

      if (msg.type === "reset_scene") {
        cavetto_web_reset_scene();
        delete latestBrowserReports.videoPlayback;
        latestPaintedRev = 0;
        needSceneReset = true;
        pendingInspector = Object.create(null);
        bridgeBatchQueue = [];
        pendingHostEvents = [];
        return;
      }

      if (msg.type === "inspector") {
        try {
          const parsed = JSON.parse(msg.payloadJson || "{}");
          if (parsed && parsed.moduleId !== undefined) {
            pendingInspector[parsed.moduleId] = parsed.value;
          } else if (parsed && typeof parsed === "object") {
            Object.assign(pendingInspector, parsed);
          }
          flushTelemetrySoon();
        } catch (_e) {}
        return;
      }

      if (msg.type === "console") {
        const fn = ["log", "info", "warn", "error", "debug"].includes(msg.level)
          ? console[msg.level] : console.log;
        fn.call(console, `[${bridgeEngine}] ${msg.message}`);
        return;
      }

      if (msg.type === "host_error") {
        recordHostError(msg.error || {source:bridgeEngine, message:"Unknown error"});
        return;
      }

      if (msg.type === "cap_call") {
        handleCapabilityCallFromWorker(msg.reqJson);
        return;
      }

      if (msg.type === "paused") {
        latestActivePause = msg.snapshot || { reason: "pause", frames: [] };
        pendingDebuggerCleared = false;
        updatePreviewHud();

        const consumedByCommand = Boolean(
          activePauseWaiter ||
            (msg.ackCmdId && workerWaiters.has(msg.ackCmdId)) ||
            activeResumeWaiter
        );
        if (!consumedByCommand) {
          pendingDebuggerPause = latestActivePause;
          pushTelemetryNow().catch(() => {});
        } else {
          pendingDebuggerPause = null;
        }

        if (activePauseWaiter) {
          const w = activePauseWaiter;
          activePauseWaiter = null;
          clearTimeout(w.timer);
          w.resolve(latestActivePause);
        }
        if (msg.ackCmdId && workerWaiters.has(msg.ackCmdId)) {
          const w = workerWaiters.get(msg.ackCmdId);
          workerWaiters.delete(msg.ackCmdId);
          clearTimeout(w.timer);
          w.resolve(latestActivePause);
        }
        if (activeResumeWaiter) {
          const w = activeResumeWaiter;
          activeResumeWaiter = null;
          clearTimeout(w.timer);
          w.resolve({ action: lastResumeAction, paused: latestActivePause });
        }
        if (inFlightDispatchCmdId) {
          const cid = inFlightDispatchCmdId;
          inFlightDispatchCmdId = null;
          sendBridgeCmdResult(cid, true, { pausedAtBreakpoint: true, pause: latestActivePause }).catch(() => {});
        }
        return;
      }

      if (msg.type === "turn_idle") {
        if (activeResumeWaiter) {
          const w = activeResumeWaiter;
          activeResumeWaiter = null;
          clearTimeout(w.timer);
          latestActivePause = null;
          pendingDebuggerCleared = true;
          updatePreviewHud();
          pushTelemetryNow().catch(() => {});
          w.resolve({ action: lastResumeAction, paused: null });
        }
        return;
      }

      if (msg.type === "cmd_result") {
        updateMailboxUsage();
        const w = workerWaiters.get(msg.id);
        if (w) {
          workerWaiters.delete(msg.id);
          clearTimeout(w.timer);
          if (msg.ok) w.resolve(msg.data || {});
          else w.reject(new Error(msg.error || "Worker command failed"));
        }
      }
    };

    runtimeWorker.postMessage({type: "init", sourceUrl: sourceUrl(bundleUrl), candidate, expiresAt:deadline});
  });
}

function workerStartupDetail(message) {
  let detail = String(message);
  const limit = 512;
  if (detail.length > limit) {
    // Worker stderr ends with the failure. Keep recent complete lines and
    // preserve the start of the error if that line alone exceeds the limit.
    const lines = detail.trimEnd().split(/\r?\n/);
    detail = lines.pop().slice(0, limit);
    while (lines.length && lines.at(-1).length + detail.length < limit) {
      detail = lines.pop() + "\n" + detail;
    }
  }
  // The Worker tail and the display limit can each split a surrogate pair.
  // The bridge rejects lone surrogates in JSON. Unicode mode keeps pairs intact.
  return detail.replace(/[\uD800-\uDFFF]/gu, "");
}

async function runGatewayAndCapabilityChecks(payload = {}) {
  const echoUrl = payload.echoUrl;
  const echoOrigin = payload.echoOrigin;
  const echoRedirectUrl = payload.echoRedirectUrl;

  const db5Probe = await probeDb5Storage();

  let deniedReason = null;
  try {
    await window.cavettoWebFetch(echoUrl);
    throw new Error("Expected ungranted fetch to be denied");
  } catch (e) {
    deniedReason = String(e.message || e);
  }

  let ssrfReason = null;
  try {
    await window.cavettoWebFetch("http://169.254.169.254/latest/meta-data/");
    throw new Error("Expected metadata SSRF to be blocked");
  } catch (e) {
    ssrfReason = String(e.message || e);
  }

  let echoResponse = null;
  if (echoOrigin && echoUrl) {
    allowedNetworkHosts.add(echoOrigin);
    const r = await window.cavettoWebFetch(echoUrl);
    echoResponse = await r.json();
  }

  let redirectReason = null;
  if (echoRedirectUrl) {
    try {
      await window.cavettoWebFetch(echoRedirectUrl);
      throw new Error("Expected redirect to 10.0.0.1 to be blocked");
    } catch (e) {
      redirectReason = String(e.message || e);
    }
  }

  let clipboardPerm = "unavailable";
  try {
    if (navigator.permissions?.query) {
      const st = await navigator.permissions.query({ name: "clipboard-write" });
      clipboardPerm = st.state;
    }
  } catch (e) {
    clipboardPerm = `error:${e.message}`;
  }

  const camProbe = window.__cavettoCapabilityCall("media.camera", "probe", {});
  const nfcProbe = window.__cavettoCapabilityCall("device.nfc", "probe", {});
  const storageSet = window.__cavettoCapabilityCall("storage.app", "set", { key: "k1", value: "v1" });
  const storageGet = window.__cavettoCapabilityCall("storage.app", "get", { key: "k1" });

  const report = {
    db5Probe,
    fetchGateway: {
      defaultDenyBlocked: deniedReason?.includes("NETWORK_SCOPE_DENIED") || deniedReason?.includes("SSRF_BLOCKED"),
      deniedReason,
      ssrfBlocked: ssrfReason?.includes("SSRF_BLOCKED"),
      ssrfReason,
      allowedEchoOk: Boolean(echoResponse?.ok),
      echoResponse,
      redirectBlocked: redirectReason?.includes("SSRF_REDIRECT_BLOCKED"),
      redirectReason,
    },
    capabilities: {
      clipboardPerm,
      camProbe,
      nfcProbe,
      storageSet,
      storageGet,
      renderer: activeRenderer(),
    },
  };
  latestBrowserReports = { ...latestBrowserReports, ...report };
  await pushTelemetryNow();
  return report;
}

function waitForPaintedFrame(minFrameSeq, requireBounds = true, timeoutMs = 1500, minRev = 0, generation, accept, signal) {
  const deadline = performance.now() + timeoutMs;
  return new Promise((resolve, reject) => {
    let reason = "no new frame";
    function clear() {
      clearTimeout(timer);
      frameWaiters.delete(inspect);
      signal?.removeEventListener("abort", cancel);
    }
    function cancel() {
      clear();
      reject(signal.reason);
    }
    function inspect() {
      if (latestFrameSeq <= minFrameSeq) return;
      if (latestPaintedRev < minRev) {
        reason = "older revision";
        return;
      }
      if (latestFrameAt > deadline) {
        reason = "frame late by " + Math.ceil(latestFrameAt - deadline) + "ms";
        return;
      }
      try {
        const snap = frameSnapshot();
        if (generation != null && snap.generation !== generation) throw Error("Stale Web render generation");
        if (snap.frameSeq <= minFrameSeq || snap.sceneRevision < minRev) {
          reason = "older snapshot";
          return;
        }
        if (requireBounds && (!snap.boundsByNode || !Object.keys(snap.boundsByNode).length)) {
          reason = "missing current bounds";
          return;
        }
        if (accept && !accept(snap)) {
          reason = "viewport offset unchanged";
          return;
        }
        resolve(snap);
      } catch (error) {
        reject(error);
      }
      clear();
    }
    const timer = setTimeout(() => {
      clear();
      const unchanged = accept && (reason === "no new frame" || reason === "viewport offset unchanged");
      reject(Error((unchanged ? "NODE_NOT_ACTIONABLE: wheel did not move a visible viewport. " : "") +
        "Timed out waiting for Rune to paint revision " + minRev +
        " (" + reason + ", budget " + timeoutMs + "ms, last painted " + latestPaintedRev +
        ", frame " + latestFrameSeq + ", previous " + minFrameSeq + ")"));
    }, timeoutMs);
    signal?.addEventListener("abort", cancel, {once:true});
    frameWaiters.add(inspect);
    // The draw can precede the Worker response that supplies its revision.
    inspect();
  });
}

// Check once before generating DOM events and again on the serialized VM
// turn. A page, VM or layout can change while a command is waiting.
function checkedInputScene(payload, geometry = false) {
  const snapshot = frameSnapshot();
  const {origin, dispatchUntilMs} = payload;
  if (!Number.isFinite(dispatchUntilMs) || dispatchUntilMs <= Date.now() ||
      origin?.pageBootId !== latestBrowserReports.pageBootId ||
      origin.generation !== snapshot.generation ||
      origin.sceneRevision !== snapshot.sceneRevision) {
    throw Error("Stale Web input command");
  }
  if (geometry && payload.geometry) {
    const {node, bounds} = payload.geometry;
    const current = snapshot.boundsByNode?.[node];
    if (!current || ["x", "y", "width", "height"].some(key => current[key] !== bounds[key])) {
      throw Error("Stale Web input geometry");
    }
  }
  return snapshot;
}

function dispatchControlEvents(payload, events) {
  return recordingDelivery("agent", () => callWorker("dispatch_events", {
    events,
    dispatchUntilMs:payload.dispatchUntilMs,
    resolveInput() {
      checkedInputScene(payload);
      return events;
    },
  }, 10000), () => events);
}

// A wheel can be handled by Rune without changing any application state.
// Its receipt needs two drawn offsets from the same generation and viewport.
function wheelRequest(payload, before) {
  if (payload.scrollDelta != null && payload.value != null) {
    throw Error("INVALID_ARGUMENT: provide one scroll delta");
  }
  const amount = payload.scrollDelta ?? payload.value ?? [0, -40];
  const delta = typeof amount === "number" ? [0, amount] : amount;
  if (!Array.isArray(delta) || delta.length !== 2 || !delta.every(Number.isFinite)
      || delta.every(value => value === 0)) {
    throw Error("INVALID_ARGUMENT: expected a nonzero finite scroll delta");
  }
  if (!Array.isArray(before.scrollViewports)) {
    throw Error("UNSUPPORTED_CAPABILITY: rebuild the Web host to measure scroll offsets");
  }
  const point = payload.resolvedPoint;
  if (!Array.isArray(point) || point.length !== 2 || !point.every(Number.isFinite)) {
    throw Error("NODE_NOT_ACTIONABLE: scroll requires a visible viewport or point");
  }
  const [x, y] = point;
  const candidates = before.scrollViewports.filter(({node, publicId}) => {
    if (payload.requestedTarget != null &&
        (node !== payload.geometry?.node || payload.requestedTarget !== publicId)) return false;
    const b = before.boundsByNode?.[node];
    return b && x >= b.x && x < b.x + b.width && y >= b.y && y < b.y + b.height;
  });
  if (!candidates.length) throw Error("NODE_NOT_ACTIONABLE: no matching scroll viewport");
  return {delta, candidates, beforeFrame: before.frameSeq};
}

function confirmWheel(request, after, capture) {
  for (const {node, publicId, offset} of request.candidates) {
    const next = after.scrollViewports?.find(item => item.node === node && item.publicId === publicId);
    if (!next || !request.delta.some((d, axis) => (offset[axis] - next.offset[axis]) * d > 0)) continue;
    capture.routedNodeId = node;
    capture.routedPublicId = publicId;
    capture.scrollReceipt = {
      version: 1, beforeFrame: request.beforeFrame, before: offset, after: next.offset,
    };
    capture.listenerInvoked = capture.events.some(event =>
      event.event_type === "scroll" && event.target_node_id === node);
    return true;
  }
  return false;
}

// Rune accepts text through its own browser editor. Dispatch a single paste
// with an in-memory payload, without reading or altering the system clipboard.
// Synthetic keydown alone does not insert printable text into a DOM field.
const composingFields = new WeakSet();

async function insertEditorText(payload, capture) {
  const id = payload.editorNode;
  const deadline = Math.min(payload.dispatchUntilMs, Date.now() + 1500);
  // The DOM focus event may precede the frame that confirms Rune focus.
  // Release capture while waiting so real user input keeps its own identity.
  activeWebInputCapture = null;
  let current = checkedInputScene(payload, true);
  while (current.focusedNode !== id && Date.now() < deadline) {
    await sleep(12);
    current = checkedInputScene(payload, true);
  }
  const field = document.activeElement;
  if (Date.now() >= deadline || current.focusedNode !== id || !field?.matches("input,textarea") ||
      field.tabIndex !== -1 || field.disabled || field.readOnly || field.inert ||
      composingFields.has(field)) {
    throw Error("NODE_NOT_ACTIONABLE: Rune did not confirm a writable editor");
  }
  if (typeof DataTransfer !== "function" || typeof ClipboardEvent !== "function") {
    throw Error("UNSUPPORTED_CAPABILITY: this browser cannot deliver editor input");
  }
  const data = new DataTransfer();
  data.setData("text/plain", payload.value);
  const paste = new ClipboardEvent("paste", {clipboardData:data, bubbles:true, cancelable:true});
  const previous = capture.events.length;
  activeWebInputCapture = capture;
  try {
    field.dispatchEvent(paste);
  } finally {
    activeWebInputCapture = null;
  }
  const edit = capture.events.slice(previous).find(event =>
    event.event_type === "input" && event.target_node_id === id && event.phase === "target");
  if (!edit) throw Error("NODE_NOT_ACTIONABLE: no Rune editor callback for this input");
  capture.routedNodeId = id;
  capture.routedPublicId = edit.public_id ?? null;
}

async function handleBridgeCommand(cmd) {
  const { cmd_id, cmd_type, payload } = cmd;
  let committed = false;
  let timing;
  try {
    let data = {};
    if (["hot_reload","apply_hmr_module","eval_source","reload_page"].includes(cmd_type)) {
      failRecordingCapture(recordingCapture, "recording_code_changed");
    }
    if (cmd_type === "host_input") {
      const received = inputNumber < inputSamples ? performance.now() : null;
      // Count one past the limit to retire any outstanding ACK for the last sample.
      if (inputSamples > 0 && inputNumber <= inputSamples) inputNumber++;
      const preInputFrame = latestFrameSeq;
      const before = checkedInputScene(payload, true);
      const preInputRev = before.sceneRevision;
      if (latestPaintedRev !== preInputRev) throw Error("Host layout is no longer current");
      const canvas = inputCanvas();
      if (!canvas) {
        throw new Error("HostInputUnavailable: no <canvas> present");
      }
      const crect = canvas.getBoundingClientRect();
      const action = String(payload?.action || "click");
      const wheel = action === "scroll" ? wheelRequest(payload, before) : null;
      const pt = Array.isArray(payload?.resolvedPoint) ? payload.resolvedPoint : null;
      // Pointer capture may travel outside the original control during a drag.
      // A located activation or edit must stay inside its painted rectangle.
      if (pt && payload.geometry && ["click", "toggle", "change", "double_click", "input", "type", "key_down"].includes(action)) {
        const { bounds } = payload.geometry;
        const [x, y] = pt;
        if (!pt.every(Number.isFinite) || !bounds || !(x >= bounds.x && x < bounds.x + bounds.width &&
            y >= bounds.y && y < bounds.y + bounds.height)) {
          throw Error("NODE_NOT_ACTIONABLE: point outside the located control");
        }
      }
      const clientX = pt ? crect.left + Number(pt[0]) : crect.left + crect.width * 0.5;
      const clientY = pt ? crect.top + Number(pt[1]) : crect.top + crect.height * 0.5;
      const mods = payload?.modifiers || {};
      const evInitBase = {
        bubbles: true,
        cancelable: true,
        composed: true,
        view: window,
        clientX,
        clientY,
        shiftKey: Boolean(mods.shift),
        ctrlKey: Boolean(mods.control || mods.ctrl),
        altKey: Boolean(mods.alt || mods.option),
        metaKey: Boolean(mods.platform || mods.meta || mods.cmd),
      };
      const dispatchPointer = (ptrType, mouseType, buttons, detail = 1) => {
        canvas.dispatchEvent(
          new PointerEvent(ptrType, {
            ...evInitBase,
            pointerId: 1,
            pointerType: "mouse",
            isPrimary: true,
            button: 0,
            buttons,
            detail,
          })
        );
        canvas.dispatchEvent(
          new MouseEvent(mouseType, {
            ...evInitBase,
            button: 0,
            buttons,
            detail,
          })
        );
      };
      const dispatchKeyName = (keyName) => {
        // Rune mirrors text fields to native editing controls. Never route
        // application automation to the Preview toolbar or Inspector.
        const active = document.activeElement;
        const target = active?.matches("input,textarea") && active.tabIndex === -1 ? active : canvas;
        const init = {
          bubbles: true,
          cancelable: true,
          key: keyName,
          shiftKey: Boolean(mods.shift),
          ctrlKey: Boolean(mods.control || mods.ctrl),
          altKey: Boolean(mods.alt || mods.option),
          metaKey: Boolean(mods.platform || mods.meta || mods.cmd),
        };
        target.dispatchEvent(new KeyboardEvent("keydown", init));
        target.dispatchEvent(new KeyboardEvent("keyup", init));
      };

      const cap = {
        routedNodeId: null,
        routedPublicId: null,
        listenerInvoked: false,
        promises: [],
        events: [],
      };
      if (received !== null) {
        timing = {
          pageBootId: latestBrowserReports.pageBootId, generation: before.generation,
          beforeFrame: preInputFrame, beforeRevision: preInputRev, received, dispatch: performance.now(),
        };
      }
      // Overlapping commands invalidate the previous measurement.
      measuredInput = timing;
      activeWebInputCapture = cap;
      try {
        if (action === "click" || action === "toggle" || action === "change") {
          const cnt = Math.max(1, Number(payload?.clickCount || 1));
          dispatchPointer("pointermove", "mousemove", 0, 0);
          dispatchPointer("pointerdown", "mousedown", 1, cnt);
          dispatchPointer("pointerup", "mouseup", 0, cnt);
          canvas.dispatchEvent(new MouseEvent("click", { ...evInitBase, button: 0, buttons: 0, detail: cnt }));
        } else if (action === "double_click") {
          dispatchPointer("pointermove", "mousemove", 0, 0);
          dispatchPointer("pointerdown", "mousedown", 1, 1);
          dispatchPointer("pointerup", "mouseup", 0, 1);
          dispatchPointer("pointerdown", "mousedown", 1, 2);
          dispatchPointer("pointerup", "mouseup", 0, 2);
          canvas.dispatchEvent(new MouseEvent("dblclick", { ...evInitBase, button: 0, buttons: 0, detail: 2 }));
        } else if (action === "pointer_down") {
          dispatchPointer("pointermove", "mousemove", 0, 0);
          dispatchPointer("pointerdown", "mousedown", 1, 1);
        } else if (action === "pointer_move") {
          dispatchPointer("pointermove", "mousemove", 0, 0);
        } else if (action === "pointer_up") {
          dispatchPointer("pointerup", "mouseup", 0, 1);
        } else if (action === "type" || action === "input") {
          if (!Number.isSafeInteger(payload.editorNode) || typeof payload.value !== "string") {
            throw Error("INVALID_ARGUMENT: type requires a resolved editor and text");
          }
          if (composingFields.has(document.activeElement)) {
            throw Error("NODE_NOT_ACTIONABLE: finish the active input method composition first");
          }
          if (pt && frameSnapshot().focusedNode !== payload.editorNode) {
            dispatchPointer("pointermove", "mousemove", 0, 0);
            dispatchPointer("pointerdown", "mousedown", 1, 1);
            dispatchPointer("pointerup", "mouseup", 0, 1);
            canvas.dispatchEvent(new MouseEvent("click", { ...evInitBase, button: 0, buttons: 0, detail: 1 }));
          }
          await insertEditorText(payload, cap);
        } else if (action === "key_down") {
          const name = payload?.value ?? "Enter";
          if (typeof name !== "string") throw Error("INVALID_ARGUMENT: expected a key name");
          if (pt) {
            // The bridge checked the named ancestor. Focus can move in
            // another frame of the same Scene before this command arrives.
            const {keyFocus} = payload.geometry ?? {};
            if (keyFocus == null || before.focusedNode !== keyFocus) {
              throw Error("NODE_NOT_ACTIONABLE: key target no longer matches focus");
            }
          }
          dispatchKeyName(name);
        } else if (action === "dismiss") {
          if (pt) {
            dispatchPointer("pointermove", "mousemove", 0, 0);
            dispatchPointer("pointerdown", "mousedown", 1, 1);
            dispatchPointer("pointerup", "mouseup", 0, 1);
          } else {
            dispatchKeyName("Escape");
          }
        } else if (wheel) {
          // Rune hit-tests this event's canvas-local CSS point. A synthetic
          // move would also change hover or interfere with a captured drag.
          canvas.dispatchEvent(
            new WheelEvent("wheel", {
              ...evInitBase,
              clientX: clientX + (canvas.clientLeft || 0),
              clientY: clientY + (canvas.clientTop || 0),
              // Rune negates the DOM pixel deltas.
              deltaX: -wheel.delta[0],
              deltaY: -wheel.delta[1],
              deltaMode: 0,
            })
          );
        } else {
          throw new Error(`unsupported host.input action '${action}'`);
        }
      } finally {
        activeWebInputCapture = null;
      }

      if (cap.events.length) {
        if (action === "click" || action === "toggle" || action === "change") {
          // A press may dismiss another overlay or blur a field before it
          // activates a control. Report the actual activation and still
          // deliver every callback to the app in its original order.
          const activation = cap.events.find(event => event.phase === "target" &&
            (event.event_type === "click" || event.event_type === "change"));
          if (activation) {
            cap.routedNodeId = activation.target_node_id;
            cap.routedPublicId = activation.public_id ?? null;
          }
        }
        cap.promises.push(dispatchControlEvents(payload, cap.events));
      }
      if (cap.promises.length > 0) {
        inFlightDispatchCmdId = cmd_id;
        try {
          await Promise.all(cap.promises);
        } finally {
          if (inFlightDispatchCmdId === cmd_id) {
            inFlightDispatchCmdId = null;
          }
        }
      }
      if (timing) timing.dispatched = performance.now();
      let snap = {};
      try {
        snap = frameSnapshot();
      } catch (_e) {}
      const committedRev = Number(snap.sceneRevision ?? 0);
      if (wheel || committedRev > preInputRev) {
        snap = await waitForPaintedFrame(preInputFrame, true, 1200, Math.max(preInputRev, committedRev),
          before.generation, wheel ? frame => confirmWheel(wheel, frame, cap) : null);
      } else {
        await sleep(20);
        snap = frameSnapshot();
      }
      await pushTelemetryNow();
      data = {
        resolvedPoint: pt,
        routedNodeId: cap.routedNodeId,
        routedPublicId: cap.routedPublicId,
        listenerInvoked: cap.listenerInvoked,
        // Executable input stays on this private command response. Telemetry
        // and public Runtime receipts retain their existing redacted summaries.
        capturedEvents: cap.events.length <= 2048 && JSON.stringify(cap.events).length <= 1024 * 1024
          ? cap.events : null,
        focusNodeId: snap.focusedNode ?? null,
        frameSeq: wheel ? snap.frameSeq : latestFrameSeq,
        scrollReceipt: cap.scrollReceipt,
      };
      if (timing && timing === measuredInput && timing.generation === snap.generation &&
          timing.pageBootId === latestBrowserReports.pageBootId) {
        performance.mark("cavetto.preview.input", { detail: {
          ...timing, observedFrame: snap.frameSeq, revision: snap.sceneRevision, frame: data.frameSeq,
          // A newer animation frame may have drawn while this packet was in flight.
          acknowledgedFrame: lastSentFrameSeq,
        } });
        if (lastSentFrameSeq < data.frameSeq) {
          timing.reply = {
            forInput: inputNumber, revision: snap.sceneRevision, frame: data.frameSeq, last: lastSentFrameSeq, count: 0,
          };
        }
      }
    } else if (cmd_type === "recording_capture") {
      data = await recordingFence(payload);
    } else if (cmd_type === "dispatch_events") {
      const preDispatchFrame = latestFrameSeq;
      const preDispatchRev = checkedInputScene(payload).sceneRevision;
      const evs = payload?.events || [];
      inFlightDispatchCmdId = cmd_id;
      try {
        await dispatchControlEvents(payload, evs);
      } finally {
        if (inFlightDispatchCmdId === cmd_id) {
          inFlightDispatchCmdId = null;
        }
      }
      let snap = {};
      try {
        snap = frameSnapshot();
      } catch (_e) {}
      const committedDispatchRev = Number(snap.sceneRevision ?? 0);
      if (committedDispatchRev > preDispatchRev) {
        await waitForPaintedFrame(preDispatchFrame, true, 1200, committedDispatchRev);
      } else {
        await sleep(20);
      }
      await pushTelemetryNow();
      data = { dispatched: evs.length, frameSeq: latestFrameSeq };
    } else if (cmd_type === "hot_reload") {
      const preReloadFrame = latestFrameSeq;
      const target = payload?.bundle || activeBundlePath;
      const reloadRes = await callWorker("hot_reload", {
        sourceUrl: sourceUrl(target), candidate:payload?.candidate, prepareUntilMs:payload?.prepareUntilMs,
      }, 33000);
      committed = true;
      if (inspectorOpen) {
        inspectorRequest?.abort();
        clearInspector();
        renderInspectorBody();
      }
      latestBrowserReports.spiderMonkeyProof = reloadRes.proof;
      dirtyBrowserReports = true;
      if (payload?.generation) {
        window.__CAVETTO_PREVIEW_GEN__ = `gen-${payload.generation}`;
      }
      const snap = await waitForPaintedFrame(preReloadFrame, true, 2000, reloadRes.proof.revision, payload?.generation);
      await pushTelemetryNow();
      // Clear only the previous reload notice after the new frame was acknowledged.
      document.querySelector('#cavetto-host-error-banner[data-source="reload"]')?.classList.remove("visible");
      updatePreviewHud(snap);
      data = { sceneRevision: snap.sceneRevision, generation: payload?.generation, proof: reloadRes.proof || null };
    } else if (cmd_type === "debug_set_breakpoint") {
      data = await callWorker(
        "debug_set_breakpoint",
        { file: payload?.file || "", line: Number(payload?.line || 1) },
        10000
      );
    } else if (cmd_type === "debug_pause") {
      if (latestActivePause && Array.isArray(latestActivePause.frames) && latestActivePause.frames.length > 0) {
        data = latestActivePause;
      } else {
        data = await callWorker("debug_pause", {}, 10000);
      }
    } else if (cmd_type === "debug_resume") {
      const action = String(payload?.action || "continue");
      lastResumeAction = action;
      const settlement = new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          if (activeResumeWaiter?.resolve === resolve) activeResumeWaiter = null;
          reject(new Error(`Timed out waiting for debug_resume '${action}'`));
        }, 10000);
        activeResumeWaiter = { resolve, reject, timer };
      });
      const encoded = textEncoder.encode(action);
      const slice = encoded.subarray(0, 4032);
      sharedU8.set(slice, 64);
      Atomics.store(ctrlI32, 1, slice.length);
      latestActivePause = null;
      updatePreviewHud();
      Atomics.store(ctrlI32, 0, 1);
      Atomics.notify(ctrlI32, 0, 1);
      data = await settlement;
    } else if (cmd_type === "debug_eval_frame") {
      if (!latestActivePause) {
        throw new Error("runtime is not currently paused");
      }
      const frameIndex = Number(payload?.frameIndex ?? 0);
      const expression = String(payload?.expression || "");
      const action = `eval:${frameIndex}:${expression}`;
      lastResumeAction = action;
      const settlement = new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          if (activeResumeWaiter?.resolve === resolve) activeResumeWaiter = null;
          reject(new Error(`Timed out waiting for debug_eval_frame (${frameIndex})`));
        }, 10000);
        activeResumeWaiter = { resolve, reject, timer };
      });
      const encoded = textEncoder.encode(action);
      if (encoded.length > 4032) {
        clearTimeout(activeResumeWaiter?.timer);
        activeResumeWaiter = null;
        throw new Error("eval expression exceeds 4032-byte Atomics buffer");
      }
      sharedU8.set(encoded, 64);
      Atomics.store(ctrlI32, 1, encoded.length);
      Atomics.store(ctrlI32, 0, 1);
      Atomics.notify(ctrlI32, 0, 1);
      const settled = await settlement;
      const pausedSnap = settled?.paused || latestActivePause;
      const evalResult = pausedSnap?.evalResult || {
        ok: false,
        error: "SpiderMonkey WASM didPause did not attach evalResult",
        snapshot: pausedSnap || { reason: "eval_complete", frames: [] },
      };
      data = {
        evalResult,
        paused: pausedSnap,
      };
    } else if (cmd_type === "capture_canvas") {
      const pngBase64 = await captureCanvasPngBase64(payload);
      data = { pngBase64, frameSeq: latestFrameSeq };
    } else if (cmd_type === "run_gateway_suite") {
      data = await runGatewayAndCapabilityChecks(payload || {});
    } else if (cmd_type === "write_db5_marker") {
      data = await writeDb5State(payload || {});
      latestBrowserReports.db5Write = data;
      await pushTelemetryNow();
    } else if (cmd_type === "reload_page") {
      await sendBridgeCmdResult(cmd_id, true, { reloading: true });
      window.location.reload();
      return;
    } else if (cmd_type === "probe_db5") {
      data = await probeDb5Storage();
      latestBrowserReports.db5Probe = data;
      await pushTelemetryNow();
    } else if (cmd_type === "motion_snapshot") {
      data = JSON.parse(cavetto_web_motion_snapshot());
    } else if (cmd_type === "motion_graph") {
      data = JSON.parse(cavetto_web_motion_graph());
    } else if (cmd_type === "motion_trace") {
      data = JSON.parse(cavetto_web_motion_trace(Number(payload?.limit || 200)));
    } else if (cmd_type === "motion_clock_set_mode") {
      data = JSON.parse(cavetto_web_clock_set_mode(String(payload?.mode || "deterministic_test")));
      await pushTelemetryNow();
    } else if (cmd_type === "motion_clock_reset") {
      data = JSON.parse(
        cavetto_web_clock_reset(BigInt(payload?.startUs || 0), String(payload?.mode || ""))
      );
      await pushTelemetryNow();
    } else if (cmd_type === "motion_clock_advance") {
      data = JSON.parse(cavetto_web_clock_advance(Number(payload?.deltaMs || 0)));
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      await pushTelemetryNow();
    } else if (cmd_type === "motion_clock_step_frame") {
      data = JSON.parse(cavetto_web_clock_step_frame(Number(payload?.dtMs || 0)));
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      await pushTelemetryNow();
    } else if (cmd_type === "motion_evaluate") {
      data = JSON.parse(cavetto_web_motion_evaluate(JSON.stringify(payload?.spec || {})));
    } else if (cmd_type === "motion_replay_trajectory") {
      data = JSON.parse(cavetto_web_motion_replay_trajectory(JSON.stringify(payload?.steps || [])));
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      await pushTelemetryNow();
    } else if (cmd_type === "render_stats") {
      data = JSON.parse(cavetto_web_render_stats());
    } else if (cmd_type === "eval_source") {
      const preEvalFrame = latestFrameSeq;
      const preEvalRev = Number(frameSnapshot()?.sceneRevision ?? 0);
      const evalRes = await callWorker(
        "eval_source",
        {
          source: String(payload?.source || ""),
          sourceUrl: String(payload?.sourceUrl || "cavetto://dev-eval.js"),
        },
        10000
      );
      const postEvalSnap = frameSnapshot();
      if (Number(postEvalSnap?.sceneRevision ?? 0) > preEvalRev) {
        await waitForPaintedFrame(preEvalFrame, true, 1200);
      }
      await pushTelemetryNow();
      data = evalRes;
    } else if (cmd_type === "apply_hmr_module") {
      const hmrRes = await callWorker(
        "apply_hmr_module",
        {
          moduleId: payload?.moduleId || null,
          source: String(payload?.source || ""),
          sourceUrl: String(payload?.sourceUrl || "cavetto-hmr://module.js"),
        },
        10000
      );
      await sleep(50);
      await pushTelemetryNow();
      const snap = frameSnapshot();
      updatePreviewHud(snap);
      data = { result: hmrRes?.value ?? hmrRes?.result ?? "hmr applied", sceneRevision: snap.sceneRevision };
    } else if (cmd_type === "read_providers") {
      data = await callWorker("read_providers", { providerId: payload?.providerId ?? null }, 8000);
    } else if (cmd_type === "edit_provider") {
      data = await callWorker(
        "edit_provider",
        {
          providerId: String(payload?.providerId || ""),
          field: String(payload?.field || ""),
          value: payload?.value,
        },
        8000
      );
      await sleep(50);
      await pushTelemetryNow();
    } else if (cmd_type === "dispatch_store_action") {
      data = await callWorker(
        "dispatch_store_action",
        { storeId: String(payload?.storeId || "default"), action: payload?.action || {} },
        8000
      );
      await sleep(50);
      await pushTelemetryNow();
    } else if (cmd_type === "install_host_override") {
      const cfg = payload?.config && typeof payload.config === "object" ? { ...payload.config, kind: payload.kind } : payload || {};
      data = await callWorker("install_host_override", { config: cfg }, 6000);
      if (typeof window !== "undefined") {
        window.__CAVETTO_HOST_OVERRIDES__ = window.__CAVETTO_HOST_OVERRIDES__ || {};
        const key = String(cfg.override_id || cfg.overrideId || cfg.fixtureId || cfg.port_id || cfg.portId || cfg.kind || "override");
        window.__CAVETTO_HOST_OVERRIDES__[key] = cfg;
      }
    } else if (cmd_type === "remove_host_override") {
      const oid = String(payload?.id || "");
      data = await callWorker("remove_host_override", { overrideId: oid }, 6000);
      if (typeof window !== "undefined" && window.__CAVETTO_HOST_OVERRIDES__) {
        delete window.__CAVETTO_HOST_OVERRIDES__[oid];
      }
    } else if (cmd_type === "storage_usage") {
      data = await callWorker("storage_usage", {}, 8000);
    } else if (cmd_type === "storage_cleanup") {
      data = await callWorker("storage_cleanup", { scope: payload?.scope, app: payload?.app }, 8000);
      await sleep(50);
      await pushTelemetryNow();
    } else {
      throw Error("Unsupported Web Preview command " + cmd_type);
    }
    await sendBridgeCmdResult(cmd_id, true, data);
  } catch (err) {
    if (cmd_type === "hot_reload") showHostErrorBanner(String(err), "reload");
    await sendBridgeCmdResult(cmd_id, false, {committed}, String(err));
  } finally {
    if (timing && timing === measuredInput) measuredInput = null;
  }
}

function startMemoryReporting(signal) {
  // Requires cross-origin isolation (COOP/COEP), which the Web Preview always sets.
  if (typeof performance.measureUserAgentSpecificMemory !== "function") {
    latestBrowserReports.uaMemoryUnavailable = "measureUserAgentSpecificMemory_unavailable";
    return;
  }
  if (!window.crossOriginIsolated) {
    latestBrowserReports.uaMemoryUnavailable = "cross_origin_isolation_missing";
    return;
  }
  // UA measurements may wait for a future garbage collection. Never start
  // a second request while the previous one is still outstanding.
  let measuring = false;
  const sample = () => {
    if (measuring || document.hidden) return;
    measuring = true;
    latestBrowserReports.uaMemoryRequestedAtMs = Math.round(performance.now());
    // Chrome-only synchronous fallback: covers the JS heap but not the wasm heap,
    // so it is reported separately from `uaMemoryBytes`.
    const legacy = performance.memory;
    if (legacy) {
      latestBrowserReports.jsHeapBytes = legacy.usedJSHeapSize;
      latestBrowserReports.jsHeapLimitBytes = legacy.jsHeapSizeLimit;
    }
    try {
      performance
        .measureUserAgentSpecificMemory()
        .then((m) => {
          if (signal.aborted) return;
          latestBrowserReports.uaMemoryBytes = m.bytes;
          latestBrowserReports.uaMemoryBreakdown = (m.breakdown || []).map((b) => ({
            types: b.types,
            bytes: b.bytes,
          }));
          latestBrowserReports.uaMemorySettledAtMs = Math.round(performance.now());
          latestBrowserReports.uaMemoryUnavailable = null;
          dirtyBrowserReports = true;
          flushTelemetrySoon();
        })
        .catch((e) => {
          if (signal.aborted) return;
          latestBrowserReports.uaMemoryUnavailable = String((e && e.message) || e);
          dirtyBrowserReports = true;
          flushTelemetrySoon();
        })
        .finally(() => { measuring = false; });
    } catch (e) {
      measuring = false;
      latestBrowserReports.uaMemoryUnavailable = `throw:${String((e && e.message) || e)}`;
      dirtyBrowserReports = true;
      flushTelemetrySoon();
    }
  };
  sample();
  const timer = setInterval(sample, 2000);
  signal.addEventListener("abort", () => clearInterval(timer), {once:true});
}

// An SDK source read stages a generation. Only overlap the read for an
// ordinary debug bundle explicitly listed by this Preview host.
async function preloadDebugSource(preparing, signal, lifetime) {
  // The optional menu must not hold up a ready engine.
  const listed = await Promise.race([populateDynamicBundles(lifetime), preparing.then(() => false)]);
  if (!listed || signal.aborted) return;
  try {
    const response = await previewRequest(sourceUrl(bundleUrl), {cache:"no-store", signal});
    const candidate = await response.json();
    if (!candidate) throw new Error("Missing preview source");
    return candidate;
  } catch (cause) {
    throw new Error("Could not load the preview bundle. Check the local build and try again.", {cause});
  }
}

async function main(lifetime = new AbortController().signal) {
  const connecting = performance.now();
  startupStatus.textContent = "Connecting to the local preview host…";
  const initialState = await (await previewRequest("/bridge/state", {
    cache:"no-store", signal:AbortSignal.any([lifetime, AbortSignal.timeout(10000)]),
  })).json();
  lifetime.throwIfAborted();
  bridgeEngine = initialState.engine;
  if (bridgeEngine !== "spidermonkey-worker") throw Error(`Unsupported Web runtime: ${bridgeEngine}`);
  window.__CAVETTO_PREVIEW_GEN__ = "gen-" + initialState.generation;
  latestBrowserReports.pageBootId = crypto.randomUUID();
  latestBrowserReports.workerBooted = false;
  if (!latestBrowserReports.crossOriginIsolated || !latestBrowserReports.sharedArrayBuffer) {
    throw Error("Cross-origin isolation and SharedArrayBuffer are required for Web Preview.");
  }
  startupStatus.textContent = "Preparing Rune, SpiderMonkey and browser storage…";
  const started = performance.now();
  // The diagnostics database is separate from the application's storage.
  // Compile both modules while the browser opens it, before booting Workers.
  const preparing = Promise.all([
    Promise.all([
      initWasm().catch(cause => {
        throw Error("Could not initialize Rune WebAssembly. Check the Web Preview kit and try again.", {cause});
      }),
      prepareEngine().catch(cause => {
        throw Error("Could not compile SpiderMonkey WebAssembly. Check the Web Preview kit and try again.", {cause});
      }),
    ]).then(() => performance.now()),
    probeDb5Storage().then(probe => ({probe, ready:performance.now()})),
  ]);
  // Share one source read even when compilation finishes first. Charge the
  // whole preparation phase, including modules and storage, to the original
  // 30 s initialization budget.
  const preparationDeadline = started + 30000;
  const preload = new AbortController();
  const preparationSignal = AbortSignal.any([lifetime, preload.signal]);
  const preparationTimer = setTimeout(() => {
    preload.abort(Error("Preparing Web Preview timed out. Check the local preview host and try again."));
  }, Math.max(0, preparationDeadline - performance.now()));
  // Module compilation and the storage probe cannot themselves be aborted.
  const canceled = new Promise((_, reject) => {
    preparationSignal.addEventListener("abort", () => reject(preparationSignal.reason), {once:true});
  });
  const [[modulesReady, storage], candidate] = await Promise.race([
    Promise.all([preparing, preloadDebugSource(preparing, preparationSignal, lifetime)]),
    canceled,
  ]).finally(() => {
    clearTimeout(preparationTimer);
    preload.abort();
  });
  lifetime.throwIfAborted();
  latestBrowserReports.db5Probe = storage.probe;
  document.addEventListener("runegpufallback", ({detail}) => {
    latestBrowserReports.gpuFallback = {stage:detail?.stage, reason:detail?.reason};
    updateRenderInfo();
    dirtyBrowserReports = true;
    flushTelemetrySoon();
  }, {signal:lifetime});
  window.addEventListener("runepanic", ({detail}) => {
    const message = "Rune failed during " + (detail?.phase || "render") + ". " + (detail?.message || "");
    recordHostError({source:"rune", message, timestampMs:Date.now()});
  }, {signal:lifetime});
  // Linux WebKit can present the previous CPU frame after a WebGL2 upload.
  // Its user agent can claim macOS. Keep Rune's 2D uploader on this platform
  // unless the host selected an uploader explicitly. WebGPU is independent.
  if (navigator.platform.startsWith("Linux") && navigator.vendor === "Apple Computer, Inc.") {
    globalThis.RUNE_CPU_GL ??= false;
  }
  cavetto_web_start(window.innerWidth || 1280, window.innerHeight || 800, BigInt(initialState.generation));

  initPreviewHud();

  startupStatus.textContent = "Opening application workers…";
  const opening = performance.now();
  const deadline = candidate && Math.max(modulesReady, storage.ready) + 30000;
  const readyMsg = await bootWorker(bundleUrl, candidate, deadline, lifetime);
  lifetime.throwIfAborted();
  const workersReady = performance.now();
  latestBrowserReports.spiderMonkeyProof = readyMsg.proof || null;
  latestBrowserReports.debuggerSupported = Boolean(readyMsg.debuggerSupported);
  latestBrowserReports.spiderMonkeyBoot = {
    connectMs: started - connecting,
    modulesMs: modulesReady - started,
    hostAndAppsMs: workersReady - modulesReady,
    storageCheckMs: storage.ready - started,
    workerBootMs: workersReady - opening,
  };

  startupStatus.textContent = "Drawing the first frame…";
  const {frameSeq, sceneRevision} = await waitForPaintedFrame(
    0, true, 10000, readyMsg.proof.revision, undefined, undefined, lifetime);
  lifetime.throwIfAborted();
  latestBrowserReports.spiderMonkeyBoot.waitForPaintMs = performance.now() - workersReady;
  previewHud.inert = false;
  latestBrowserReports.workerBooted = true;
  latestBrowserReports.firstInteractiveMs = Math.round(performance.now() * 1000) / 1000;
  startMemoryReporting(lifetime);
  dirtyBrowserReports = true;
  // The HUD needs only the two counters. Telemetry still reads fresh geometry.
  updatePreviewHud(frameSeq === latestFrameSeq && sceneRevision === latestPaintedRev
    ? {frameSeq, sceneRevision} : null);
  try {
    await pushTelemetryNow();
  } catch (error) {
    // The pending delivery owns a retry. Keep polling and surface the fault.
    if (lifetime.aborted) return;
    showHostErrorBanner("Initial frame was not acknowledged. " + error.message);
  }

  // Non-blocking poll loop: debug commands (pause, stack, step, continue) arrive
  // and settle even while another Worker command is blocked at a breakpoint.
  let pollFailures = 0;
  while (controllerId && !lifetime.aborted) {
    try {
      const r = await controllerRequest("/bridge/poll", {signal:AbortSignal.any([lifetime, AbortSignal.timeout(5000)])});
      pollFailures = 0;
      if (r.ok) {
        const msg = await r.json();
        if (lifetime.aborted) return;
        expectedRecordingCaptureId = msg.recordingCaptureId ?? null;
        if (recordingCapture && recordingCapture.id !== expectedRecordingCaptureId) {
          failRecordingCapture(recordingCapture, "recording_capture_revoked");
        }
        updateWatchFeedback(msg?.watchFailure);
        if (controllerId && msg?.command) {
          void handleBridgeCommand(msg.command);
        }
      }
    } catch (error) {
      if (lifetime.aborted) return;
      pollFailures++;
      expectedRecordingCaptureId = null;
      failRecordingCapture(recordingCapture, "recording_host_disconnected");
      if ([401,403,410].includes(error.status)) runtimeWorker.revokeMedia();
      if (pollFailures === 3) showHostErrorBanner("Web Preview lost its host. " + error.message);
    }
    await sleep(Math.min(2000, 50 * 2 ** Math.min(pollFailures, 6)));
  }
}

async function launchPreview(onFailure, lifetime) {
  try {
    await main(lifetime);
  } catch (error) {
    if (lifetime?.aborted) return;
    const detail = String(error?.message || error).slice(0, 1024);
    const message = latestBrowserReports.pageBootId
      ? detail
      : "Check that the local preview host is running. " + detail;
    // Freeze late frames and offer retry while the controller still owns
    // the lock. A stalled failure report must not keep the loading UI up.
    startupFailed = true;
    const failure = new Error(message, {cause:error});
    onFailure?.(failure);
    // Only the page holding the controller lock may report a failed boot.
    // Before WASM is ready there is no Scene to poll or frame to acknowledge.
    if (latestBrowserReports.pageBootId && !telemetrySequence && !latestFrameSeq) {
      await controllerRequest("/bridge/telemetry", {
        method:"POST", headers:{"Content-Type":"application/json"}, signal:AbortSignal.timeout(2000),
        body:JSON.stringify({
          browserReports:latestBrowserReports, telemetrySeq:1, resetScene:true,
          boundsByNode:{}, focusedNode:null, batchOps:[], sceneRev:0, frameSeq:0, paintedRev:0,
          hostErrors:[{source:"startup", message, timestampMs:Date.now()}],
        }),
      }).catch(() => {});
    } else if (latestBrowserReports.pageBootId) {
      // Worker.onerror may have queued this error before rejecting startup.
      // The controller closes when we return, before its flush timer can run.
      if (!allHostErrors.some(item => item.message === message)) {
        recordHostError({source:"startup", message, timestampMs:Date.now()});
      }
      await pushTelemetryNow().catch(() => {});
    }
    throw failure;
  }
}

const BUSY_MESSAGE = "Web Preview is already active in another tab. Close it and refresh this page.";
let controllerId;
let previewActive = false;

function controllerRequest(path, options) {
  if (!controllerId) throw Error("Preview controller closed");
  const headers = new Headers(options.headers);
  headers.set("X-Cavetto-Controller", controllerId);
  return previewRequest(path, {...options, headers});
}

async function ownPreview(onFailure) {
  const lifetime = new AbortController();
  let leaving = false;
  const release = () => {
    leaving = true;
    lifetime.abort();
  };
  async function controllerFailure(error) {
    // Chromium can reject a fetch between pagehide listeners. Let the event
    // finish before deciding whether a network error was caused by navigation.
    const networkError = error instanceof TypeError;
    if (networkError && !leaving) await sleep(0);
    if (leaving && (networkError || error.name === "AbortError")) return;
    throw error;
  }
  async function connect() {
    const connecting = setTimeout(() => lifetime.abort(), 10000);
    const response = await previewRequest("/bridge/controller", {
      cache:"no-store", signal:lifetime.signal,
    }).catch(controllerFailure).catch(error => {
      if (error.status === 409) throw Error(BUSY_MESSAGE);
      throw Error("Check that the local preview host is running. " + error.message, {cause:error});
    }).finally(() => clearTimeout(connecting));
    if (leaving) return;
    controllerId = response.headers.get("X-Cavetto-Controller");
    if (!controllerId) throw Error("Missing Preview controller");
    // The bridge holds the response open until this document goes away.
    const disconnected = response.text().then(
      () => { throw Error("Preview controller closed"); },
      controllerFailure,
    );
    try {
      await Promise.race([launchPreview(onFailure, lifetime.signal), disconnected]);
    } finally {
      // Retire this controller before the Web Lock callback returns. The
      // browser can take another turn to finish releasing the lock.
      controllerId = undefined;
      clearTimeout(telemetryTimer);
      telemetryTimer = null;
      lifetime.abort();
    }
  }
  // A delayed Web Lock grant must not start a page that has already left.
  window.addEventListener("pagehide", release, {once:true});
  try {
    if (!navigator.locks) return await connect();
    await navigator.locks.request("cavetto-preview-page", {ifAvailable:true}, lock => {
      if (leaving) return;
      if (!lock) throw Error(BUSY_MESSAGE);
      return connect();
    });
  } finally {
    window.removeEventListener("pagehide", release);
    lifetime.abort();
  }
}

// Web Locks also catch contention before connecting. The bridge arbitrates
// across browser profiles and on browsers without Web Locks.
export async function startPreview(onFailure) {
  // Reject reentry before touching the current owner's callbacks or state.
  if (previewActive) throw Error(BUSY_MESSAGE);
  // Other hosts can import the drop adapter without replacing their input sink.
  window.cavettoWebFetch = cavettoWebFetch;
  window.__cavettoCapabilityCall = previewCapabilityCall;
  window.__cavettoWebHostOnEvents = previewHostOnEvents;
  window.__cavettoWebHostOnCapture = previewHostOnCapture;
  window.__cavettoWebHostOnFrame = previewHostOnFrame;
  trackFileGestures();
  document.addEventListener("compositionstart", event => composingFields.add(event.target), true);
  for (const type of ["compositionend", "blur"]) {
    document.addEventListener(type, event => composingFields.delete(event.target), true);
  }
  previewActive = true;
  try {
    await ownPreview(onFailure);
  } catch (error) {
    startupFailed = true;
    throw error;
  } finally {
    previewActive = false;
  }
}
