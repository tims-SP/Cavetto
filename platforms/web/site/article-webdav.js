// @ts-check
// FTR-ECO-003 and CTR-NETWORK-GATEWAY. Trusted Files host only.
// Never give an application the directory, the authorization callback or this handle.
import { filesWebDAVPlan, MAX_ARTICLE_BYTES, webDAVResponse } from "../../../apps/foundation/files-webdav.ts";
export { canVerifyWebDAV, webDAVJournal } from "../../../apps/foundation/files-webdav.ts";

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
 * @typedef {{directory:string, name:string, sha256:string, bytes:number}} Metadata
 */

const denied = Object.freeze({status:"denied"});
const unknown = Object.freeze({status:"unknown"});

/** @param {ArrayBuffer} buffer */
async function digest(buffer) {
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", buffer));
  return Array.from(hash, b => b.toString(16).padStart(2, "0")).join("");
}

/**
 * After restart the host must match the fixed admin-approved collection and
 * consume fresh user consent for this exact GET in authorize(). A match
 * recovers the content only. It cannot confirm the original upload.
 * @param {Metadata} metadata
 * @param {Host} host
 */
export async function verifyArticleWebDAV(metadata, host) {
  try {
    return await articleAccess(metadata, host).check("verify");
  } catch {
    return denied;
  }
}

/** @param {Metadata} metadata @param {Host} host @param {Uint8Array<ArrayBuffer>} [data] */
function articleAccess({directory, name, sha256, bytes}, host, data) {
  const {authorize, signal, developmentLoopback = false} = host;
  if (typeof authorize !== "function" || !(signal instanceof AbortSignal)) {
    throw new TypeError("Missing WebDAV authority");
  }
  if (!AbortSignal.any || !AbortSignal.timeout) throw new TypeError("WebDAV cancellation unavailable");
  const base = collection(directory, developmentLoopback);
  /** @param {Scope["purpose"]} purpose */
  function planFor(purpose) {
    const plan = filesWebDAVPlan({sha256, bytes, purpose});
    if (!plan || plan.version !== 1 || plan.name !== name ||
        plan.method !== (purpose === "create" ? "PUT" : "GET")) return null;
    return plan;
  }
  // Validate both upload steps before PUT. Each request still needs live consent.
  const create = data ? planFor("create") : null;
  const read = planFor(data ? "readback" : "verify");
  if (!read || (data && !create)) throw new TypeError("Invalid article version");
  const url = new URL(name, base);
  const target = url.href;
  const receipt = {file:name, bytes, sha256};

  /** @param {Scope["purpose"]} purpose */
  function request(purpose) {
    if (!data && (purpose !== "verify" || url.origin !== location.origin)) return null;
    const plan = purpose === "create" ? create : purpose === "verify" && data ? planFor("verify") : read;
    if (!plan) return null;
    const {method, timeoutMs} = plan;
    const scope = Object.freeze({directory:base, target, method, purpose, name, sha256, bytes});
    try {
      if (signal.aborted || authorize(scope) !== true || signal.aborted) return null;
    } catch {
      return null;
    }
    // The deadline also covers consuming the body and verifying its digest.
    const deadline = performance.now() + timeoutMs;
    const lifetime = AbortSignal.any([signal, AbortSignal.timeout(timeoutMs)]);
    const response = fetch(target, {
      method, credentials:"omit", redirect:"error", mode:data ? "cors" : "same-origin", cache:"no-store",
      referrerPolicy:"no-referrer", signal:lifetime,
      ...(plan.method === "PUT" && data
        ? {headers:{"If-None-Match":plan.ifNoneMatch, "Content-Type":plan.contentType}, body:data} : {}),
    });
    // A busy event loop can deliver the timeout after the result microtask.
    return {response, plan, expired:() => lifetime.aborted || performance.now() >= deadline};
  }

  // Compare against the snapshot if available, otherwise hash the bounded body.
  // Do not trust a length header, ETag, or a successful PUT alone.
  /** @param {"readback"|"verify"} purpose */
  async function check(purpose) {
    let downloaded;
    try {
      const pending = request(purpose);
      if (!pending) return purpose === "verify" ? denied : unknown;
      const response = await pending.response;
      if (pending.expired() || webDAVResponse(pending.plan, response.status) !== "compare" || !response.body) {
        response.body?.cancel().catch(() => {});
        return unknown;
      }
      if (!data) downloaded = new Uint8Array(bytes);
      const reader = response.body.getReader();
      let offset = 0;
      try {
        for (;;) {
          const {done, value} = await reader.read();
          if (pending.expired()) return unknown;
          if (done) break;
          if (value.length > bytes - offset) return unknown;
          if (data && value.some((b, i) => b !== data[offset + i])) return unknown;
          downloaded?.set(value, offset);
          offset += value.length;
        }
      } finally {
        reader.cancel().catch(() => {});
      }
      if (offset !== bytes || (downloaded && await digest(downloaded.buffer) !== sha256)) return unknown;
      if (pending.expired()) return unknown;
      return {status:purpose === "readback" ? "saved" : "recovered", ...receipt};
    } catch {
      return unknown;
    } finally {
      downloaded?.fill(0);
    }
  }

  return {request, check};
}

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
  if (!(bytes instanceof Uint8Array) || !bytes.length || bytes.length > MAX_ARTICLE_BYTES) {
    throw new TypeError("Invalid article version");
  }
  const data = new Uint8Array(bytes);
  const {request, check} = articleAccess({directory, name, sha256, bytes:data.length}, host, data);
  new TextDecoder("utf-8", {fatal:true}).decode(data);
  if (await digest(data.buffer) !== sha256) throw new TypeError("Article version changed");
  let attempted = false;
  return Object.freeze({
    async create() {
      if (attempted) return denied;
      attempted = true;
      try {
        const pending = request("create");
        if (!pending) return denied;
        const response = await pending.response;
        response.body?.cancel().catch(() => {});
        if (pending.expired()) return unknown;
        const step = webDAVResponse(pending.plan, response.status);
        if (step === "conflict") return {status:"conflict", file:name};
        if (step === "readback") return check("readback");
        if (step === "failed") return {status:"failed"};
      } catch {
        // The server may have committed before a timeout, disconnect or abort.
      }
      return unknown;
    },
    verify:() => check("verify"),
  });
}
