// @ts-check
// FTR-ECO-003 and CTR-NETWORK-GATEWAY. Trusted Files host only.
// Never give an application the directory, the authorization callback or this handle.

/** @param {string} input @param {boolean} developmentLoopback */
function collection(input, developmentLoopback) {
  const invalid = () => new TypeError("Invalid WebDAV collection");
  // Check the wire spelling before URL removes dot segments or normalizes a host.
  if (typeof input !== "string" || input.length > 4096 || /[\s\\?#\x00-\x1f\x7f]/u.test(input)) throw invalid();
  const parts = /^https?:\/\/([^/]+)(\/.*)?$/u.exec(input);
  if (!parts || /[@%]/.test(parts[1])) throw invalid();
  const path = parts[2] ?? "/";
  if (path.includes("//") || path.split("/").some(part => part === "." || part === "..") ||
      /%(?![\da-f]{2})|%(?:2e|2f|5c|25|0[\da-f]|1[\da-f]|7f)/i.test(path)) throw invalid();
  let url;
  try {
    url = new URL(input);
    decodeURIComponent(path);
  } catch {
    throw invalid();
  }
  const loopback = ["127.0.0.1", "[::1]", "localhost"];
  if (url.protocol !== "https:" && !(developmentLoopback === true &&
      loopback.includes(location.hostname) && loopback.includes(url.hostname) &&
      parts[1] === url.host)) throw invalid();
  if (!url.pathname.endsWith("/")) url.pathname += "/";
  return url.href;
}

/**
 * @typedef {Readonly<{directory:string, target:string, name:string, sha256:string,
 *   bytes:number, method:"PUT"|"GET", purpose:"create"|"readback"|"verify"}>} Scope
 * @typedef {{authorize:(scope:Scope) => boolean, signal:AbortSignal, developmentLoopback?:boolean}} Host
 */

/**
 * Snapshot the version before confirmation. Preparation performs no I/O.
 * The host must check current user consent, generation and Network Gateway
 * policy synchronously for each exact scope, and abort the lease on revocation.
 * Only approve collections known to enforce atomic If-None-Match: *.
 * A create grant includes the read-back. A later Verify needs fresh consent.
 * @param {{directory:string, name:string, sha256:string, bytes:Uint8Array}} article
 * @param {Host} host
 */
export async function prepareArticleWebDAV({directory, name, sha256, bytes}, host) {
  const {authorize, signal, developmentLoopback = false} = host;
  if (typeof authorize !== "function" || !(signal instanceof AbortSignal)) {
    throw new TypeError("Missing WebDAV authority");
  }
  if (!AbortSignal.any || !AbortSignal.timeout) throw new TypeError("WebDAV cancellation unavailable");
  const base = collection(directory, developmentLoopback);
  if (typeof sha256 !== "string" || !/^[a-f0-9]{64}$/.test(sha256) ||
      name !== "article-" + sha256.slice(0, 16) + ".txt" ||
      !(bytes instanceof Uint8Array) || !bytes.length || bytes.length > 256 * 1024) {
    throw new TypeError("Invalid article version");
  }
  const data = new Uint8Array(bytes);
  new TextDecoder("utf-8", {fatal:true}).decode(data);
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", data));
  if (Array.from(hash, b => b.toString(16).padStart(2, "0")).join("") !== sha256) {
    throw new TypeError("Article version changed");
  }
  const target = new URL(name, base).href;
  const receipt = {file:name, bytes:data.length, sha256};
  const denied = Object.freeze({status:"denied"});
  const unknown = Object.freeze({status:"unknown"});
  let attempted = false;

  /** @param {Scope["purpose"]} purpose */
  function request(purpose) {
    const write = purpose === "create";
    const method = write ? "PUT" : "GET";
    const scope = Object.freeze({directory:base, target, method, purpose, name, sha256, bytes:data.length});
    try {
      if (signal.aborted || authorize(scope) !== true || signal.aborted) return null;
    } catch {
      return null;
    }
    return fetch(target, {
      method, credentials:"omit", redirect:"error", mode:"cors", cache:"no-store",
      referrerPolicy:"no-referrer", signal:AbortSignal.any([signal, AbortSignal.timeout(30000)]),
      ...(write ? {headers:{"If-None-Match":"*", "Content-Type":"text/plain;charset=UTF-8"}, body:data} : {}),
    });
  }

  // Compare decoded response bytes directly against the pinned snapshot.
  // Do not trust a length header, ETag, or a successful PUT alone.
  /** @param {"readback"|"verify"} purpose */
  async function check(purpose) {
    try {
      const pending = request(purpose);
      if (!pending) return purpose === "verify" ? denied : unknown;
      const response = await pending;
      if (response.status !== 200 || !response.body) {
        response.body?.cancel().catch(() => {});
        return unknown;
      }
      const reader = response.body.getReader();
      let offset = 0;
      try {
        for (;;) {
          const {done, value} = await reader.read();
          if (done) break;
          if (value.length > data.length - offset || value.some((b, i) => b !== data[offset + i])) return unknown;
          offset += value.length;
        }
      } finally {
        reader.cancel().catch(() => {});
      }
      if (offset !== data.length || signal.aborted) return unknown;
      return {status:purpose === "readback" ? "saved" : "recovered", ...receipt};
    } catch {
      return unknown;
    }
  }

  return Object.freeze({
    async create() {
      if (attempted) return denied;
      attempted = true;
      try {
        const pending = request("create");
        if (!pending) return denied;
        const response = await pending;
        response.body?.cancel().catch(() => {});
        if (response.status === 409 || response.status === 412) return {status:"conflict", file:name};
        if (response.status === 201) return check("readback");
        if ([400, 401, 403, 404, 405, 413, 415, 422].includes(response.status)) return {status:"failed"};
      } catch {
        // The server may have committed before a timeout, disconnect or abort.
      }
      return unknown;
    },
    verify:() => check("verify"),
  });
}
