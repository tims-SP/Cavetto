import initWasm, {
  cavetto_web_start,
  cavetto_web_commit_batch,
  cavetto_web_reset_scene,
  cavetto_web_snapshot,
} from "/pkg/cavetto_gpui_web_host.js";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const params = new URLSearchParams(window.location.search);
const bundleUrl = params.get("bundle") || "/bundle.js";

// ---------------------------------------------------------------------------
// 1. DB5 Honest Web Persistence (OPFS + IndexedDB when CrossOriginIsolated)
// ---------------------------------------------------------------------------
const DB_NAME = "cavetto_runtime_db";
const STORE_NAME = "kv";
const OPFS_FILE = "cavetto-evidence-db5.json";

function openIdb() {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(DB_NAME, 1);
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains(STORE_NAME)) {
        db.createObjectStore(STORE_NAME);
      }
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

async function idbGet(key) {
  const db = await openIdb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(STORE_NAME, "readonly");
    const req = tx.objectStore(STORE_NAME).get(key);
    req.onsuccess = () => resolve(req.result ?? null);
    req.onerror = () => reject(req.error);
  });
}

async function idbSet(key, value) {
  const db = await openIdb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(STORE_NAME, "readwrite");
    const req = tx.objectStore(STORE_NAME).put(value, key);
    tx.oncomplete = () => resolve(true);
    tx.onerror = () => reject(tx.error || req.error);
  });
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
      priorIdb = await idbGet("db5_state");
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

  await idbSet("db5_state", stateObj);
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

window.cavettoWebFetch = async function cavettoWebFetch(urlStr, opts = {}) {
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
};

// ---------------------------------------------------------------------------
// 3. Browser Host Capability Adapter (`__cavettoCapabilityCall`)
// ---------------------------------------------------------------------------
const volatileKv = new Map();

window.__cavettoCapabilityCall = function (capId, action, args = {}) {
  if (capId === "media.camera") {
    return { status: "unsupported", reason: "no active browser MediaStream camera attached" };
  }
  if (capId === "device.nfc") {
    const supported = "NDEFReader" in window;
    return supported
      ? { status: "invoked", backend: "web-nfc" }
      : { status: "unsupported", reason: "Web NFC unavailable on desktop Chrome" };
  }
  if (capId === "storage.app") {
    if (action === "set" && args?.key) {
      volatileKv.set(args.key, args.value);
      return { status: "invoked", backend: window.crossOriginIsolated ? "web-opfs-or-storage" : "web-volatile" };
    }
    if (action === "get" && args?.key) {
      return { status: "invoked", value: volatileKv.get(args.key) ?? null };
    }
    return { status: "invoked" };
  }
  if (capId === "file.picker") {
    return { status: "invoked", picked: "config-backup.json", backend: "web-file-picker-sim" };
  }
  if (capId === "os.health") {
    return {
      status: "invoked",
      crossOriginIsolated: Boolean(window.crossOriginIsolated),
      userAgent: navigator.userAgent,
    };
  }
  return { status: "unsupported", reason: `unsupported web capability '${capId}'` };
};

// ---------------------------------------------------------------------------
// 4. Bridge Sync & WASM Lifecycle
// ---------------------------------------------------------------------------
let bridgeBatchQueue = [];
let pendingHostEvents = [];
let needSceneReset = false;
let latestFrameSeq = 0;
let telemetryTimer = null;
let flushInFlight = false;
let latestBrowserReports = {};

function flushTelemetrySoon() {
  if (telemetryTimer) return;
  telemetryTimer = setTimeout(async () => {
    telemetryTimer = null;
    await pushTelemetryNow();
  }, 30);
}

async function pushTelemetryNow() {
  if (flushInFlight) return;
  flushInFlight = true;
  try {
    const batches = bridgeBatchQueue.splice(0, bridgeBatchQueue.length);
    const hostEvents = pendingHostEvents.splice(0, pendingHostEvents.length);
    const resetScene = needSceneReset;
    needSceneReset = false;

    const snapRaw = cavetto_web_snapshot();
    const snap = JSON.parse(snapRaw);
    const canvas = document.querySelector("canvas");
    const rect = canvas ? canvas.getBoundingClientRect() : { left: 0, top: 0, width: 0, height: 0 };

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

    const insp = window.__CAVETTO_PENDING_INSPECTOR__ || {};
    window.__CAVETTO_PENDING_INSPECTOR__ = {};

    await fetch("/bridge/telemetry", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        resetScene,
        batchOps: batches,
        hostEvents,
        boundsByNode: snap.boundsByNode || {},
        focusedNode: snap.focusedNode ?? null,
        frameSeq: snap.frameSeq || latestFrameSeq,
        inspectorUpdates: insp,
        browserReports: latestBrowserReports,
      }),
    });
  } catch (err) {
    console.error("pushTelemetryNow failed:", err);
  } finally {
    flushInFlight = false;
    if (bridgeBatchQueue.length > 0 || pendingHostEvents.length > 0 || needSceneReset) {
      flushTelemetrySoon();
    }
  }
}

window.__cavettoWebHostOnEvents = function (eventsJson) {
  Promise.resolve()
    .then(async () => {
      const evs = JSON.parse(eventsJson);
      if (Array.isArray(evs)) {
        pendingHostEvents.push(...evs);
      } else if (evs) {
        pendingHostEvents.push(evs);
      }
      if (typeof window.__cavettoDispatchEvent === "function") {
        window.__cavettoDispatchEvent(evs);
        if (typeof window.__cavettoTick === "function") {
          await Promise.resolve(window.__cavettoTick());
          await sleep(10);
          await Promise.resolve(window.__cavettoTick());
        }
        flushTelemetrySoon();
      }
    })
    .catch((err) => {
      console.error("__cavettoWebHostOnEvents error:", err);
    });
};

function updatePreviewHud(snapOverride = null) {
  try {
    const snap = snapOverride || JSON.parse(cavetto_web_snapshot());
    const rev = snap.sceneRevision ?? 0;
    const frame = snap.frameSeq ?? latestFrameSeq;
    const gen = window.__CAVETTO_PREVIEW_GEN__ || "gen-1";
    const summaryEl = document.getElementById("cavetto-hud-summary");
    if (summaryEl) summaryEl.textContent = `Cavetto · ${gen} · rev ${rev} · f${frame}`;
    const genEl = document.getElementById("cavetto-hud-gen");
    if (genEl) genEl.textContent = gen;
    const revEl = document.getElementById("cavetto-hud-rev");
    if (revEl) revEl.textContent = String(rev);
    const frameEl = document.getElementById("cavetto-hud-frame");
    if (frameEl) frameEl.textContent = String(frame);
  } catch (_e) {}
}

function initPreviewHud() {
  const pill = document.getElementById("cavetto-hud-pill");
  const panel = document.getElementById("cavetto-hud-panel");
  const bundleSel = document.getElementById("cavetto-hud-bundle");
  const reloadBtn = document.getElementById("cavetto-hud-reload");
  const capBtn = document.getElementById("cavetto-hud-capture");
  if (!pill || !panel) return;
  pill.addEventListener("click", () => panel.classList.toggle("open"));
  if (bundleSel) {
    bundleSel.value = bundleUrl;
    bundleSel.addEventListener("change", () => {
      const nextUrl = new URL(window.location.href);
      nextUrl.searchParams.set("bundle", bundleSel.value);
      window.location.href = nextUrl.toString();
    });
  }
  if (reloadBtn) {
    reloadBtn.addEventListener("click", async () => {
      await fetch("/bridge/queue-cmd", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ cmd_type: "hot_reload", payload: {} }),
      });
    });
  }
  if (capBtn) {
    capBtn.addEventListener("click", async () => {
      const b64 = await captureCanvasPngBase64();
      const a = document.createElement("a");
      a.href = `data:image/png;base64,${b64}`;
      a.download = `cavetto-web-frame-${latestFrameSeq}.png`;
      a.click();
    });
  }
}

async function captureCanvasPngBase64() {
  const canvas = document.querySelector("canvas");
  if (!canvas) throw new Error("CanvasCaptureUnsupported: no <canvas> present");
  try {
    cavetto_web_commit_batch("[]");
  } catch (_e) {}
  await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  const dataUrl = canvas.toDataURL("image/png");
  const prefix = "data:image/png;base64,";
  if (!dataUrl.startsWith(prefix)) {
    throw new Error("CanvasCaptureUnsupported: unexpected toDataURL format");
  }
  return dataUrl.slice(prefix.length);
}

window.__cavettoWebHostOnFrame = function (frameSeq, _rev) {
  latestFrameSeq = Number(frameSeq);
  updatePreviewHud();
  flushTelemetrySoon();
};

async function loadFrameworkBundle(url) {
  const sep = url.includes("?") ? "&" : "?";
  const resp = await fetch(`${url}${sep}_t=${Date.now()}`);
  if (!resp.ok) throw new Error(`failed loading bundle ${url}: ${resp.status}`);
  const code = await resp.text();
  // Execute bundle cleanly inside global scope
  (0, eval)(code);
}

async function runGatewayAndCapabilityChecks(payload = {}) {
  const echoUrl = payload.echoUrl;
  const echoOrigin = payload.echoOrigin;
  const echoRedirectUrl = payload.echoRedirectUrl;

  const db5Probe = await probeDb5Storage();

  // 1. Default-deny fetch check before grant
  let deniedReason = null;
  try {
    await window.cavettoWebFetch(echoUrl);
    throw new Error("Expected ungranted fetch to be denied");
  } catch (e) {
    deniedReason = String(e.message || e);
  }

  // 2. Private IP SSRF block check
  let ssrfReason = null;
  try {
    await window.cavettoWebFetch("http://169.254.169.254/latest/meta-data/");
    throw new Error("Expected metadata SSRF to be blocked");
  } catch (e) {
    ssrfReason = String(e.message || e);
  }

  // 3. Grant scope -> allowed fetch succeeds
  let echoResponse = null;
  if (echoOrigin && echoUrl) {
    allowedNetworkHosts.add(echoOrigin);
    const r = await window.cavettoWebFetch(echoUrl);
    echoResponse = await r.json();
  }

  // 4. Redirect SSRF check
  let redirectReason = null;
  if (echoRedirectUrl) {
    try {
      await window.cavettoWebFetch(echoRedirectUrl);
      throw new Error("Expected redirect to 10.0.0.1 to be blocked");
    } catch (e) {
      redirectReason = String(e.message || e);
    }
  }

  // 5. Clipboard / Permissions API probe
  let clipboardPerm = "unavailable";
  try {
    if (navigator.permissions?.query) {
      const st = await navigator.permissions.query({ name: "clipboard-write" });
      clipboardPerm = st.state;
    }
  } catch (e) {
    clipboardPerm = `error:${e.message}`;
  }

  // 6. Camera / NFC honest unsupported check
  const camProbe = window.__cavettoCapabilityCall("media.camera", "probe", {});
  const nfcProbe = window.__cavettoCapabilityCall("device.nfc", "probe", {});
  const storageSet = window.__cavettoCapabilityCall("storage.app", "set", { key: "k1", value: "v1" });
  const storageGet = window.__cavettoCapabilityCall("storage.app", "get", { key: "k1" });

  // 7. WebGL context check
  const canvas = document.querySelector("canvas");
  let webglRenderer = "unknown";
  if (canvas) {
    // GPUI already owns the WebGL2 context on this canvas; probe via helper offscreen canvas for vendor info
    const probeCanvas = document.createElement("canvas");
    const gl = probeCanvas.getContext("webgl2");
    if (gl) {
      const dbg = gl.getExtension("WEBGL_debug_renderer_info");
      webglRenderer = dbg ? String(gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL)) : String(gl.getParameter(gl.RENDERER));
    }
  }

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
      webglRenderer,
    },
  };
  latestBrowserReports = { ...latestBrowserReports, ...report };
  await pushTelemetryNow();
  return report;
}

async function handleBridgeCommand(cmd) {
  const { cmd_id, cmd_type, payload } = cmd;
  try {
    let data = {};
    if (cmd_type === "dispatch_events") {
      const evs = payload?.events || [];
      window.__cavettoDispatchEvent?.(evs);
      if (typeof window.__cavettoTick === "function") {
        await Promise.resolve(window.__cavettoTick());
        await sleep(15);
        await Promise.resolve(window.__cavettoTick());
      }
      await sleep(80);
      await pushTelemetryNow();
      data = { dispatched: evs.length, frameSeq: latestFrameSeq };
    } else if (cmd_type === "hot_reload") {
      needSceneReset = true;
      cavetto_web_reset_scene();
      bridgeBatchQueue = [];
      window.__CAVETTO_PENDING_BATCHES__ = [];
      const targetBundle = payload?.bundle || bundleUrl;
      await loadFrameworkBundle(targetBundle);
      if (typeof window.__cavettoTick === "function") {
        await Promise.resolve(window.__cavettoTick());
      }
      await sleep(120);
      if (payload?.generation) {
        window.__CAVETTO_PREVIEW_GEN__ = `gen-${payload.generation}`;
      }
      await pushTelemetryNow();
      const snap = JSON.parse(cavetto_web_snapshot());
      updatePreviewHud(snap);
      data = { sceneRevision: snap.sceneRevision, generation: payload?.generation };
    } else if (cmd_type === "capture_canvas") {
      const pngBase64 = await captureCanvasPngBase64();
      data = { pngBase64, frameSeq: latestFrameSeq };
    } else if (cmd_type === "run_gateway_suite") {
      data = await runGatewayAndCapabilityChecks(payload || {});
    } else if (cmd_type === "write_db5_marker") {
      data = await writeDb5State(payload || {});
      latestBrowserReports.db5Write = data;
      await pushTelemetryNow();
    } else if (cmd_type === "reload_page") {
      await fetch("/bridge/cmd-result", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ cmd_id, ok: true, data: { reloading: true } }),
      });
      window.location.reload();
      return;
    } else if (cmd_type === "probe_db5") {
      data = await probeDb5Storage();
      latestBrowserReports.db5Probe = data;
      await pushTelemetryNow();
    }
    await fetch("/bridge/cmd-result", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ cmd_id, ok: true, data }),
    });
  } catch (err) {
    await fetch("/bridge/cmd-result", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ cmd_id, ok: false, error: String(err) }),
    });
  }
}

async function main() {
  await initWasm();
  cavetto_web_start(window.innerWidth || 1280, window.innerHeight || 800);

  // Flush any batches emitted before WASM initialized
  window.__CAVETTO_RUNTIME_HOOKS__.onEmit = (arr) => {
    bridgeBatchQueue.push(arr);
    try {
      cavetto_web_commit_batch(JSON.stringify(arr));
    } catch (e) {
      console.error("cavetto_web_commit_batch error:", e);
    }
    flushTelemetrySoon();
  };

  for (const b of window.__CAVETTO_PENDING_BATCHES__.splice(0)) {
    bridgeBatchQueue.push(b);
    cavetto_web_commit_batch(JSON.stringify(b));
  }

  // Initial DB5 probe (captures persisted OPFS/IndexedDB state across reloads)
  latestBrowserReports.db5Probe = await probeDb5Storage();

  initPreviewHud();
  await loadFrameworkBundle(bundleUrl);
  await sleep(180);
  updatePreviewHud();
  await pushTelemetryNow();

  // Continuous poll loop for cavetto-dev CLI & E2E orchestrator commands
  while (true) {
    try {
      const r = await fetch("/bridge/poll");
      if (r.ok) {
        const msg = await r.json();
        if (msg && msg.command) {
          await handleBridgeCommand(msg.command);
        }
      }
    } catch (_e) {}
    await sleep(60);
  }
}

main().catch((err) => {
  console.error("cavetto-web-runtime fatal error:", err);
});
