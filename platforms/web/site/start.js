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
retry.addEventListener("click", () => location.reload());
element("#notice button").addEventListener("click", () => notice.setAttribute("hidden", ""));

/** @param {string} message */
function warn(message) {
  element("#notice span").textContent = message;
  notice.removeAttribute("hidden");
}

/** @param {string} message */
function fail(message) {
  startup.removeAttribute("hidden");
  statusLine.textContent = message;
  retry.removeAttribute("hidden");
}

async function cacheApplication() {
  if (!navigator.serviceWorker) throw new Error("Offline storage unavailable");
  // Registration can stall independently of activation. Neither phase may
  // permanently hold the online workspace behind offline setup.
  /** @type {ServiceWorkerRegistration} */
  const registration = await new Promise((resolve, reject) => {
    const timeout = setTimeout(() => reject(new Error("Offline registration timed out")), 8000);
    navigator.serviceWorker.register("/offline.js", {updateViaCache:"none"}).then(value => {
      clearTimeout(timeout);
      resolve(value);
    }, error => {
      clearTimeout(timeout);
      reject(error);
    });
  });
  // An update can start after register() resolves, or already be waiting
  // after a refresh. Keep the current generation until the last tab closes.
  /** @type {ServiceWorker | undefined} */
  let watched;
  function watch() {
    const worker = registration.installing ?? registration.waiting;
    if (!worker || worker === watched) return;
    watched = worker;
    const changed = () => {
      if (worker.state === "installed") {
        if (registration.active) warn("Update ready. Close all Cavetto tabs and reopen to use it.");
      } else if (worker.state === "redundant") {
        warn(registration.active ? "Update failed. This version is still available. Reopen online to retry."
          : "Offline setup failed. Reopen Cavetto online to retry.");
      } else return;
      worker.removeEventListener("statechange", changed);
    };
    worker.addEventListener("statechange", changed);
    changed();
  }
  registration.addEventListener("updatefound", watch);
  watch();
  // A first-load Firefox worker must finish activation before the workspace
  // starts dedicated workers that can block in Atomics.wait. An activated
  // registration is sufficient: clients.claim/controllerchange is not a gate.
  await new Promise((resolve, reject) => {
    /** @type {ServiceWorker | undefined} */
    let current;
    let finished = false;
    const timeout = setTimeout(() => finish(new Error("Offline activation timed out")), 8000);
    /** @param {Error=} error */
    function finish(error) {
      if (finished) return;
      finished = true;
      clearTimeout(timeout);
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
    registration.addEventListener("updatefound", changed);
    changed();
  });
}

async function start() {
  if (!isSecureContext || !crossOriginIsolated || typeof SharedArrayBuffer !== "function" ||
      typeof globalThis.WebAssembly?.compileStreaming !== "function" || self !== top) {
    fail("Open Cavetto directly on a secure site with browser isolation enabled. The host must serve COOP and COEP headers.");
    return;
  }
  if (!navigator.locks || !navigator.storage || !navigator.storage.getDirectory && !globalThis.indexedDB) {
    fail("This browser needs Web Locks and private site storage. Allow site data and try again.");
    return;
  }
  // Foundation coordinates individual file saves. Keep its in-memory indexes
  // single-writer too, including while a tab is hidden or in the background.
  await navigator.locks.request("cavetto-web-workspace", {ifAvailable:true}, async lock => {
    if (!lock) {
      fail("Cavetto is open in another tab. Close that tab before opening this workspace here.");
      return;
    }
    await cacheApplication().catch(() => warn("Offline use is unavailable. Stay online to reopen Cavetto."));
    const {launch} = await import("./application.js");
    await launch(warn, fail, {version:1, selection:"local-file"});
    startup.setAttribute("hidden", "");
    // The browser drops this lock when it destroys the document. A restored
    // back/forward-cache page must never resume from stale private indexes.
    await new Promise(resolve => window.addEventListener("pagehide", resolve, {once:true}));
  });
}

window.addEventListener("pageshow", event => {
  if (event.persisted) location.reload();
});
start().catch(() => fail("Could not open Cavetto. Check the connection and available site storage, then try again."));
