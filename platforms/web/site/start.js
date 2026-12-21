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
  const registration = await navigator.serviceWorker.register("/offline.js", {updateViaCache:"none"});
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
    const {launch} = await import("./application.js");
    await launch(warn, fail);
    startup.setAttribute("hidden", "");
    cacheApplication().catch(() => warn("Offline use is unavailable. Stay online to reopen Cavetto."));
    // The browser drops this lock when it destroys the document. A restored
    // back/forward-cache page must never resume from stale private indexes.
    await new Promise(resolve => window.addEventListener("pagehide", resolve, {once:true}));
  });
}

window.addEventListener("pageshow", event => {
  if (event.persisted) location.reload();
});
start().catch(() => fail("Could not open Cavetto. Check the connection and available site storage, then try again."));
