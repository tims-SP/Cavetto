// Browser-native module. Keep startup independent of the generated bindings,
// so broken or incomplete installations still have a recovery path.
// @ts-check
/** @param {string} selector */
function element(selector) {
  const target = document.querySelector(selector);
  if (!(target instanceof HTMLElement)) throw new Error("Missing workspace element");
  return target;
}

const startup = element("#startup");
const statusLine = element("#status");
const retry = element("#retry");
const notice = element("#notice");
let noticeVersion = 0;
// A launch or application callback may settle after this page has left.
const lifetime = typeof AbortController === "function" ? new AbortController() : undefined;
const signal = lifetime?.signal;
const hidden = new Promise(resolve => window.addEventListener("pagehide", () => {
  lifetime?.abort();
  resolve(undefined);
}, {once:true}));
retry.addEventListener("click", () => location.reload(), {once:true, signal});
// Until this module loads, the HTML link is the only way to retry inside the app.
document.querySelector("#startup-help")?.setAttribute("hidden", "");
element("#notice button").addEventListener("click", () => notice.setAttribute("hidden", ""));

/** @param {string} message */
function warn(message) {
  if (signal?.aborted) return;
  noticeVersion++;
  element("#notice span").textContent = message;
  notice.removeAttribute("hidden");
}

/** @param {string} [message] */
function fail(message = "Could not open Cavetto. Check the connection and available site storage, then try again.") {
  if (signal?.aborted || !retry.hasAttribute("hidden")) return;
  startup.removeAttribute("hidden");
  statusLine.textContent = message;
  retry.removeAttribute("hidden");
}

// Give registration and activation separate deadlines. A timeout lets the
// online workspace start, but the installation can still finish in this tab.
/** @param {AbortSignal} signal */
function prepareOffline(signal) {
  return new Promise(resolve => {
    /** @type {number | undefined} */
    let offlineWarning;
    let timeout = setTimeout(unavailable, 8000);
    function release() {
      clearTimeout(timeout);
      signal.removeEventListener("abort", release);
      resolve(undefined);
    }
    function unavailable() {
      if (signal.aborted || offlineWarning !== undefined) return;
      warn("Offline use is unavailable. Reopen Cavetto online to retry setup.");
      offlineWarning = noticeVersion;
      release();
    }
    signal.addEventListener("abort", release, {once:true});
    cacheApplication(signal, () => {
      if (offlineWarning !== undefined) return;
      clearTimeout(timeout);
      timeout = setTimeout(unavailable, 8000);
    }).then(() => {
      // A storage or update warning may now own the same banner.
      if (!signal.aborted && offlineWarning === noticeVersion) notice.setAttribute("hidden", "");
      release();
    }, unavailable);
  });
}

/**
 * @param {AbortSignal} signal
 * @param {() => void} registered
 */
async function cacheApplication(signal, registered) {
  if (!navigator.serviceWorker) throw new Error("Offline storage unavailable");
  const registration = await navigator.serviceWorker.register("/offline.js", {updateViaCache:"none"});
  signal.throwIfAborted();
  registered();
  // An update can start after register() resolves, or already be waiting
  // after a refresh. Keep the current generation until the last tab closes.
  /** @type {ServiceWorker | undefined} */
  let watched;
  function watch() {
    const worker = registration.installing ?? registration.waiting;
    if (!worker || worker === watched) return;
    watched = worker;
    const changed = () => {
      if (worker !== watched) {
        worker.removeEventListener("statechange", changed);
        return;
      }
      if (worker.state === "installed") {
        if (registration.active) warn("Update ready. Close all Cavetto tabs and reopen to use it.");
      } else if (worker.state === "redundant") {
        // The activation wait owns first-install failures, including after its deadline.
        if (registration.active && registration.active !== worker) {
          warn("Update failed. This version is still available. Reopen online to retry.");
        }
      } else return;
      worker.removeEventListener("statechange", changed);
    };
    worker.addEventListener("statechange", changed, {signal});
    changed();
  }
  registration.addEventListener("updatefound", watch, {signal});
  watch();
  // A first-load Firefox worker must finish activation before the workspace
  // starts dedicated workers that can block in Atomics.wait. An activated
  // registration is sufficient: clients.claim/controllerchange is not a gate.
  await new Promise((resolve, reject) => {
    /** @type {ServiceWorker | undefined} */
    let current;
    let finished = false;
    const cancel = () => finish();
    /** @param {Error=} error */
    function finish(error) {
      if (finished) return;
      finished = true;
      signal.removeEventListener("abort", cancel);
      current?.removeEventListener("statechange", changed);
      registration.removeEventListener("updatefound", changed);
      if (error) reject(error);
      else resolve(undefined);
    }
    function changed() {
      const worker = registration.active ?? registration.installing ?? registration.waiting;
      if (worker !== current) {
        current?.removeEventListener("statechange", changed);
        current = worker ?? undefined;
        current?.addEventListener("statechange", changed);
      }
      if (!current) finish(new Error("Offline worker unavailable"));
      else if (current.state === "activated") finish();
      else if (current.state === "redundant") finish(new Error("Offline activation failed"));
    }
    signal.addEventListener("abort", cancel, {once:true});
    registration.addEventListener("updatefound", changed);
    changed();
  });
}

// Match openLibrary's storage choice without opening a database or prompting.
// Browsers can deny even the getter when site data is disabled.
function workspaceLocks() {
  try {
    const locks = navigator.locks;
    if (typeof locks?.request !== "function") return;
    const directory = navigator.storage?.getDirectory;
    if (directory ? typeof directory === "function" : typeof globalThis.indexedDB?.open === "function") {
      return locks;
    }
  } catch {
    // Use the storage recovery message below, including for SecurityError.
  }
}

async function start() {
  if (!globalThis.isSecureContext || !globalThis.crossOriginIsolated || typeof SharedArrayBuffer !== "function" ||
      typeof globalThis.WebAssembly?.compileStreaming !== "function" || self !== top) {
    fail("Open Cavetto directly on a secure site with browser isolation enabled. The host must serve COOP and COEP headers.");
    return;
  }
  if (!signal || typeof Worker !== "function" || typeof globalThis.AbortSignal?.any !== "function" ||
      typeof AbortSignal.timeout !== "function" || typeof signal.throwIfAborted !== "function") {
    fail("Cavetto needs Web Workers and modern abort signals. Update your browser and try again.");
    return;
  }
  const locks = workspaceLocks();
  if (!locks) {
    fail("This browser needs Web Locks and private site storage. Allow site data and try again.");
    return;
  }
  // Foundation coordinates individual file saves. Keep its in-memory indexes
  // single-writer too, including while a tab is hidden or in the background.
  await locks.request("cavetto-web-workspace", {ifAvailable:true}, async lock => {
    if (signal.aborted) return;
    if (!lock) {
      fail("Cavetto is open in another tab. Close that tab before opening this workspace here.");
      return;
    }
    await prepareOffline(signal);
    if (signal.aborted) return;
    // launch() cannot bound a stalled download of its own module graph.
    /** @type {number | undefined} */
    let timer;
    /** @type {Promise<never>} */
    const timeout = new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error("Workspace download timed out")), 60000);
    });
    // Offer recovery immediately, but never admit a writer during cleanup.
    let retiring;
    try {
      const application = await Promise.race([import("./application.js"), hidden, timeout])
        .finally(() => clearTimeout(timer));
      if (!application || signal.aborted) return;
      await application.launch(warn, fail, signal, pending => {
        retiring = pending.catch(() => {
          fail("Could not close the workspace. Reopen Cavetto to continue.");
          return hidden;
        });
      });
      if (signal.aborted) return;
      // The host can stop after its first frame but before this continuation.
      if (retry.hasAttribute("hidden")) startup.setAttribute("hidden", "");
      await hidden;
    } catch {
      // launch() still needs the host, engine and built-in bundles after
      // the module graph has loaded. Keep a more specific startup failure.
      if (signal.aborted || !retry.hasAttribute("hidden")) return;
      if (navigator.onLine !== false) return fail();
      fail("Could not load the workspace while offline. Reconnect and try again.");
      window.addEventListener("online", () => {
        if (!signal.aborted) statusLine.textContent = "Your browser is back online. Try opening the workspace again.";
      }, {once:true, signal});
    } finally {
      await retiring;
    }
  });
}

window.addEventListener("pageshow", event => {
  if (event.persisted) location.reload();
});
start().catch(() => fail());
