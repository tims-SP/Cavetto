// @ts-check
// Spec: docs/product/features/FTR-ECO-003-article-save.md
// The deployment fixes one collection on this origin. Only the trusted page
// owns its URL, permission lifetime and the per-request network authority.
import { mountSaveLocation } from "./save-location.js";
import { prepareArticleWebDAV, verifyArticleWebDAV } from "./article-webdav.js";

/**
 * @typedef {{bytes:number, sha256:string, status:string | null}} Version
 * @typedef {{id:string, label:string}} Destination
 * @typedef {{webdavAccess:"allow"|"revoke", remoteOffer?:Destination, remoteCheck?:Destination}} View
 * @typedef {{status?:string} | null} Receipt
 * @typedef {{url:string, signal:AbortSignal}} Grant
 * @typedef {() => boolean} Gesture
 */

/** @param {unknown} record */
function previousStatus(record) {
  if (!record || typeof record !== "object" || !("result" in record)) return;
  const result = record.result;
  if (result === null) return null;
  if (typeof result === "object" && result && Object.keys(result).join() === "status" &&
      "status" in result && typeof result.status === "string") return result.status;
}

const terminal = new Set(["conflict", "failed", "cancelled"]);
const recheckable = new Set([null, "unknown", "recovered", "saved"]);

/** @param {unknown} record @returns {Version | null} */
function journalVersion(record) {
  const status = previousStatus(record);
  if (!record || typeof record !== "object" || !("webdav" in record) || record.webdav !== 1 ||
      Object.keys(record).sort().join() !== "bytes,result,sha256,webdav" ||
      !("sha256" in record) || typeof record.sha256 !== "string" || !/^[0-9a-f]{64}$/.test(record.sha256) ||
      !("bytes" in record) || typeof record.bytes !== "number" || !Number.isSafeInteger(record.bytes) ||
      record.bytes < 1 || record.bytes > 262144 ||
      status === undefined || (!recheckable.has(status) && !(status && terminal.has(status)))) return null;
  return {sha256:record.sha256, bytes:record.bytes, status};
}

/** @param {() => void} changed */
export function filesWebDAV(changed) {
  const settings = document.querySelectorAll('meta[name="cavetto-webdav"]');
  if (settings.length !== 1 || !(settings[0] instanceof HTMLMetaElement) || settings[0].content !== "/dav/" ||
      !AbortSignal.any || !AbortSignal.timeout || !crypto.randomUUID) return null;
  const slot = document.createElement("div");
  slot.id = "files-location";
  document.body.append(slot);
  /** @type {{candidate:object, grant:Grant, id:string} | null} */
  let offer = null;
  /** @type {Version | null} */
  let pending = null;
  let inAccessTurn = false;
  const locationPanel = mountSaveLocation(slot, {webdav:settings[0].content}, () => {
    offer = null;
    // Rune publishes a synchronous revoke at the end of this input turn.
    // A second publication would invalidate the next click. Dialog replies
    // and changes from the page itself still need their own wake.
    if (!inAccessTurn) changed();
  });
  if (!locationPanel) {
    slot.remove();
    return null;
  }

  const ui = locationPanel;
  /** @param {unknown} record */
  function restore(record) {
    // Retire verification of the old journal, not a new save's chooser.
    if (pending && offer?.candidate === pending) offer = null;
    const version = journalVersion(record);
    if (version?.status && terminal.has(version.status)) {
      pending = null;
      return {status:version.status};
    }
    pending = version;
    // A previous session cannot attest to the current remote content. No
    // automatic probe on cold start, including after a successful upload.
    return {status:"unknown"};
  }

  /** @param {object | null} picker @param {Receipt} receipt @param {unknown} busy */
  function project(picker, receipt, busy) {
    const grant = ui.current;
    /** @type {View} */
    const state = {webdavAccess:grant ? "revoke" : "allow"};
    const candidate = picker || (receipt?.status === "unknown" && pending);
    if (busy || !grant || !candidate || grant.signal.aborted) {
      offer = null;
      return state;
    }
    if (offer?.candidate !== candidate || offer.grant.signal !== grant.signal) {
      offer = {candidate, grant, id:crypto.randomUUID()};
    }
    state[picker ? "remoteOffer" : "remoteCheck"] = {id:offer.id, label:"Site folder"};
    return state;
  }

  /** @param {unknown} id @param {object | null} picker @param {Receipt} receipt @param {Gesture | undefined} gesture */
  function claim(id, picker, receipt, gesture) {
    const candidate = picker || (receipt?.status === "unknown" && pending);
    if (!candidate || !offer || offer.candidate !== candidate || offer.id !== id ||
        offer.grant.signal !== ui.current?.signal || offer.grant.signal.aborted) return null;
    // Files disables the picker on confirmation. Retire this offer even if
    // the gesture expired so publish sends new choices instead of skipping a duplicate.
    const {grant} = offer;
    offer = null;
    if (!gesture?.()) return null;
    const verify = picker ? null : pending;
    const purposes = verify ? ["verify"] : ["create", "readback"];
    function live() {
      // An already claimed check belongs to one restored entry. A later
      // restore can contain the same digest, size and status.
      return (!verify || pending === verify) && !grant.signal.aborted && ui.current?.signal === grant.signal;
    }
    return {
      verify, live,
      /** @param {{sha256:string, name:string, bytes:number|Uint8Array<ArrayBuffer>}} data @param {() => void} reading */
      async send(data, reading) {
        const {sha256, name} = data;
        const bytes = typeof data.bytes === "number" ? data.bytes : data.bytes.length;
        const directory = grant.url;
        /** @type {Parameters<typeof verifyArticleWebDAV>[1]} */
        const host = {
          signal:grant.signal, developmentLoopback:location.protocol === "http:",
          authorize(scope) {
            if (!live() || scope.purpose !== purposes[0] || scope.directory !== directory ||
                scope.target !== directory + name || scope.sha256 !== sha256 || scope.bytes !== bytes ||
                scope.method !== (scope.purpose === "create" ? "PUT" : "GET")) return false;
            purposes.shift();
            if (scope.method === "GET") reading();
            return true;
          },
        };
        let result;
        if (verify) {
          if (bytes !== verify.bytes || sha256 !== verify.sha256) return {status:"unknown"};
          result = await verifyArticleWebDAV({directory, name, bytes, sha256}, host);
        } else {
          if (!(data.bytes instanceof Uint8Array)) return {status:"failed"};
          const upload = await prepareArticleWebDAV({directory, name, bytes:data.bytes, sha256}, host);
          result = await upload.create();
        }
        if (result.status === "denied") return {status:verify ? "unknown" : "failed"};
        if (result.status === "recovered" || result.status === "saved") {
          // The host slot may have disappeared during read-back without
          // aborting the request. Keep the version for an explicit recheck.
          if (!live()) return {status:"unknown"};
          return {status:result.status, sha256, bytes};
        }
        return {status:result.status};
      },
    };
  }

  return {
    restore, project, claim,
    /** @param {unknown} record */
    resumeCheck(record) {
      // Saved and recovered entries from a previous session are also
      // unconfirmed here. A newer outcome for the same bytes is a different entry.
      if (!pending || !this.matches(record, pending)) return;
      // A fresh candidate invalidates any button from before the chooser.
      return restore(record);
    },
    /** @param {unknown} id @param {Gesture | undefined} gesture */
    setAccess(id, gesture) {
      if (!gesture || id !== (ui.current ? "revoke" : "allow")) return;
      inAccessTurn = true;
      try { ui.request(gesture); }
      finally { inAccessTurn = false; }
    },
    dispose() { ui.dispose(); slot.remove(); },
    /** @param {unknown} record @param {Version} version */
    matches(record, version) {
      const current = journalVersion(record);
      return current && recheckable.has(current.status) && current.status === version.status &&
        current.sha256 === version.sha256 && current.bytes === version.bytes;
    },
  };
}
