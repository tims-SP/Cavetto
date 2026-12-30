// @ts-check
// Spec: docs/product/features/FTR-ECO-003-article-save.md
// The caller owns deployment, catalog, consent and generation checks.
const MAX_FEED_BYTES = 2 * 1024 * 1024;
const TIMEOUT_MS = 10000;

/**
 * Read the exact site feed under a single, revocable host grant.
 * @param {string} url
 * @param {AbortSignal} signal
 * @returns {Promise<string>}
 */
async function readSiteFeed(url, signal) {
  if (location.protocol !== "https:" || typeof url !== "string" ||
      url !== `${location.origin}/feed.xml` || !(signal instanceof AbortSignal) ||
      !AbortSignal.any || !AbortSignal.timeout) {
    throw new TypeError("Invalid site feed grant");
  }
  const deadline = performance.now() + TIMEOUT_MS;
  const lifetime = AbortSignal.any([signal, AbortSignal.timeout(TIMEOUT_MS)]);
  function checkLifetime() {
    if (lifetime.aborted) throw new DOMException("Site feed cancelled", "AbortError");
    if (performance.now() >= deadline) {
      throw new DOMException("Site feed timed out", "TimeoutError");
    }
  }

  checkLifetime();
  const response = await fetch(url, {
    method:"GET", mode:"same-origin", credentials:"omit", cache:"no-store",
    redirect:"error", referrerPolicy:"no-referrer", signal:lifetime,
  });
  const body = response.body;
  if (!body) throw new Error("Missing site feed body");
  const reader = body.getReader();
  try {
    checkLifetime();
    if (response.status !== 200 || response.redirected || response.url !== url ||
        response.headers.has("Content-Range") ||
        /^\s*multipart\/byteranges\s*(?:;|$)/i.test(response.headers.get("Content-Type") ?? "")) {
      throw new Error("Invalid site feed response");
    }
    const length = response.headers.get("Content-Length");
    if (length !== null && (!/^\d+$/.test(length) || Number(length) > MAX_FEED_BYTES)) {
      throw new Error("Invalid site feed length");
    }
    // Fetch exposes decoded bytes. Encoded Content-Length is a wire size.
    const encoded = response.headers.get("Content-Encoding");
    const bytes = new Uint8Array(MAX_FEED_BYTES);
    let offset = 0;
    for (;;) {
      const {done, value} = await reader.read();
      checkLifetime();
      if (done) break;
      if (value.byteLength > MAX_FEED_BYTES - offset) {
        throw new Error("Site feed too large");
      }
      bytes.set(value, offset);
      offset += value.byteLength;
    }
    if (!offset) throw new Error("Empty site feed");
    if (length !== null && (!encoded || /^identity$/i.test(encoded)) && offset !== Number(length)) {
      throw new Error("Incomplete site feed");
    }
    const text = new TextDecoder("utf-8", {fatal:true}).decode(bytes.subarray(0, offset));
    checkLifetime();
    return text;
  } finally {
    reader.cancel().catch(() => {});
    reader.releaseLock();
  }
}

// Only the trusted release page owns this deployment setting. Neither a
// program message nor an imported URL can supply a fetch destination.
/**
 * @param {AbortSignal} lifetime
 * @param {(heading:string, name:string, action:string, signal:AbortSignal) => Promise<unknown>} confirm
 * @param {<T>(operation:Promise<T>) => Promise<T>} track
 */
export function siteFeed(lifetime, confirm, track) {
  if (self !== top || !isSecureContext || location.protocol !== "https:" ||
      !AbortSignal.any || !AbortSignal.timeout || !crypto.randomUUID) return null;
  const url = location.origin + "/feed.xml";
  const retirement = new AbortController();
  const active = AbortSignal.any([lifetime, retirement.signal]);
  const setting = document.querySelector('meta[name="cavetto-reader-feed"]');
  function current() {
    const settings = document.querySelectorAll('meta[name="cavetto-reader-feed"]');
    return !active.aborted && settings.length === 1 && settings[0] === setting &&
      setting instanceof HTMLMetaElement && setting.content === "/feed.xml";
  }
  if (!current()) return null;
  const watch = new MutationObserver(changes => {
    // Removal and reinsertion in a single turn still retire this setting.
    if (!current() || changes.some(change => change.target === setting ||
        Array.from(change.removedNodes).some(node => node.contains(setting)))) retirement.abort();
  });
  watch.observe(document, {subtree:true, childList:true, attributes:true, attributeFilter:["name", "content"]});
  active.addEventListener("abort", () => watch.disconnect(), {once:true});
  /** @type {AbortSignal | undefined} */
  let approval;
  return Object.freeze({
    url, current, signal:active,
    /** @param {boolean} site @param {AbortSignal} signal */
    async ask(site, signal) {
      approval = undefined;
      if (!current() || signal.aborted || document.visibilityState !== "visible") return false;
      const accepted = await track(confirm(
        site ? "Allow this subscription in this tab?" : "Refresh this subscription once?",
        url + (site ? " · Each refresh requires separate approval." :
          " · This requests a new copy without cookies and saves the articles in Reader."),
        site ? "Allow for this tab" : "Refresh once",
        AbortSignal.any([active, signal, AbortSignal.timeout(60_000)])));
      if (accepted !== true || !current() || signal.aborted || document.visibilityState !== "visible") return false;
      if (!site) approval = signal;
      return true;
    },
    /** @param {AbortSignal} signal */
    async read(signal) {
      if (signal !== approval || !current() || signal.aborted || document.visibilityState !== "visible") {
        throw Error("Subscription no longer available");
      }
      approval = undefined;
      const text = await track(readSiteFeed(url, AbortSignal.any([active, signal])));
      if (!current() || signal.aborted) throw Error("Subscription changed");
      return text;
    },
  });
}
