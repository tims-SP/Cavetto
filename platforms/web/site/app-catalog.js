// @ts-check
// Spec: docs/product/features/FTR-ECO-005-independent-apps.md
// Only the trusted page gets these closures. The site cannot supply a URL
// or a publisher key through a listing, and no request runs at startup.
const ROOT = "/v1/apps";
const TIMEOUT = 30_000;

/**
 * @typedef {{id:string,version:number,name:string,publisher:string,digest:string,capabilities:string[]}} Listing
 * @param {AbortSignal} lifetime
 * @param {(bytes:Uint8Array, signal:AbortSignal) => Promise<Listing[]>} verify
 * @param {(bytes:ArrayBuffer) => Promise<string>} digest
 */
export function appCatalog(lifetime, verify, digest) {
  if (self !== top || !isSecureContext || location.protocol !== "https:" ||
      !AbortSignal.any || !AbortSignal.timeout || !crypto.subtle) return null;
  const selector = 'meta[name="cavetto-app-catalog"]';
  const setting = document.querySelector(selector);
  const origin = location.origin;
  const retirement = new AbortController();
  const active = AbortSignal.any([lifetime, retirement.signal]);
  function current() {
    const settings = document.querySelectorAll(selector);
    return !active.aborted && location.origin === origin && settings.length === 1 &&
      settings[0] === setting && setting instanceof HTMLMetaElement && setting.content === ROOT;
  }
  if (!current()) return null;
  const watch = new MutationObserver(changes => {
    if (!current() || changes.some(change => change.target === setting ||
        Array.from(change.removedNodes).some(node => node.contains(setting)))) retirement.abort();
  });
  watch.observe(document, {subtree:true, childList:true, attributes:true, attributeFilter:["name", "content"]});
  active.addEventListener("abort", () => watch.disconnect(), {once:true});

  /**
   * @param {AbortSignal} signal
   * @param {Listing} [entry] Only a selection from the Rust parser.
   */
  async function read(signal, entry) {
    const url = origin + ROOT + (entry ? "/" + entry.id + "/" + entry.version : "");
    const type = entry ? "application/octet-stream" : "application/json";
    const limit = entry ? (32 << 20) + 64 : 512 << 10;
    const deadline = performance.now() + TIMEOUT;
    const request = AbortSignal.any([active, signal, AbortSignal.timeout(TIMEOUT)]);
    function check() {
      request.throwIfAborted();
      if (!current() || document.visibilityState !== "visible" || performance.now() >= deadline) {
        throw Error("Catalog selection expired");
      }
    }
    check();
    const response = await fetch(url, {
      method:"GET", mode:"same-origin", credentials:"omit", cache:"no-store",
      redirect:"error", referrerPolicy:"no-referrer", signal:request,
    });
    if (!response.body) throw Error("Missing catalog response");
    const reader = response.body.getReader();
    try {
      check();
      const headers = response.headers;
      const length = headers.get("Content-Length");
      if (response.status !== 200 || response.redirected || response.url !== url ||
          headers.has("Content-Range") || headers.has("Content-Encoding") ||
          headers.get("Content-Type") !== type || !length || !/^[1-9][0-9]*$/.test(length) ||
          Number(length) > limit || (entry && Number(length) <= 64)) throw Error("Invalid catalog response");
      const bytes = new Uint8Array(Number(length));
      let offset = 0;
      for (;;) {
        const {done, value} = await reader.read();
        check();
        if (done) break;
        if (value.byteLength > bytes.length - offset) throw Error("Excess catalog response bytes");
        bytes.set(value, offset);
        offset += value.byteLength;
      }
      if (offset !== bytes.length) throw Error("Incomplete catalog response");
      if (entry && await digest(bytes.buffer) !== entry.digest) throw Error("Package digest mismatch");
      check();
      return bytes;
    } finally {
      reader.cancel().catch(() => {});
      reader.releaseLock();
    }
  }

  /** @param {AbortSignal} signal */
  async function browse(signal) {
    const selection = AbortSignal.any([active, signal]);
    const rows = await verify(await read(selection), selection);
    selection.throwIfAborted();
    if (!current() || document.visibilityState !== "visible") throw Error("Catalog closed");
    return rows.map(info => {
      Object.freeze(info.capabilities);
      Object.freeze(info);
      return Object.freeze({
        info,
        async download() { return (await read(selection, info)).buffer; },
      });
    });
  }
  return browse;
}
