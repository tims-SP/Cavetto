// Spec: docs/rfcs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md §5.5
export const BOARD_IMAGE_LIMIT = 48 * 1024 * 1024;
export const BOARD_HISTORY_LIMIT = 64 * 1024;
export const BOARD_ITEM_COUNT = 32;
const PNG = "image/png";
const PNG_HEADER = [137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82];

export function boardSnapshotId(value) {
  return typeof value === "string" && /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(value);
}

function hasFields(value, fields) {
  return value !== null && typeof value === "object" && Object.keys(value).length === fields.length &&
    fields.every(field => Object.hasOwn(value, field));
}

function boundedText(value, limit) {
  return typeof value === "string" && value.length > 0 && value.length <= limit &&
    !/[\uD800-\uDFFF]/u.test(value) && new TextEncoder().encode(value).byteLength <= limit;
}

function isGeneration(value) {
  return (typeof value === "string" && value.length > 0) || (Number.isSafeInteger(value) && value >= 0);
}

const ORIGIN_KEYS = ["sourceId", "itemId", "objectVersion"];
const HISTORY_SOURCE_KEYS = [...ORIGIN_KEYS, "capturedAt", "ownerId", "state"];

function sameSource(left, right) {
  return HISTORY_SOURCE_KEYS.every(key => left[key] === right[key]);
}

function sameEndpoint(left, right) {
  return left !== undefined && left !== null && left.instanceId === right.instanceId &&
    left.generation === right.generation;
}

function sameHistory(context, offer) {
  return context?.selected?.kind === "history-text" && sameSource(context.selected, offer.selection) &&
    context.selected.selectionId === offer.selection.selectionId && sameEndpoint(context.sender, offer.sender) &&
    sameEndpoint(context.recipient, offer.recipient) && context.grantGeneration === offer.grantGeneration;
}

function historyMetadata(source) {
  return Number.isSafeInteger(source.capturedAt) && source.capturedAt >= 0 &&
    boundedText(source.ownerId, 256) && boundedText(source.state, 128);
}

export function validHistorySnapshot(snapshot) {
  return hasFields(snapshot, ["kind", "snapshotId", "source", "text"]) &&
    snapshot.kind === "history-text" && boardSnapshotId(snapshot.snapshotId) &&
    hasFields(snapshot.source, HISTORY_SOURCE_KEYS) &&
    ORIGIN_KEYS.every(key => boundedText(snapshot.source[key], 256)) &&
    boundedText(snapshot.text, BOARD_HISTORY_LIMIT) && historyMetadata(snapshot.source);
}

// The earlier Board projection wrote the same recorded metadata at the top
// level. Only the read path converts it. The durable bytes are left alone.
export function readBoardHistorySnapshot(value) {
  if (validHistorySnapshot(value)) return value;
  if (!hasFields(value, ["kind", "snapshotId", "source", "text", "timestamp", "owner", "status"]) ||
      !hasFields(value.source, ORIGIN_KEYS)) return;
  const {kind, snapshotId, source, text, timestamp, owner, status} = value;
  const snapshot = {kind, snapshotId, text, source:{...source, capturedAt:timestamp, ownerId:owner, state:status}};
  return validHistorySnapshot(snapshot) ? snapshot : undefined;
}

async function pngDigest(blob) {
  if (!(blob instanceof Blob) || blob.type !== PNG || blob.size < PNG_HEADER.length ||
      blob.size > BOARD_IMAGE_LIMIT) return;
  const header = new Uint8Array(await blob.slice(0, PNG_HEADER.length).arrayBuffer());
  if (!PNG_HEADER.every((value, index) => value === header[index])) return;
  return new Uint8Array(await crypto.subtle.digest("SHA-256", await blob.arrayBuffer()));
}

// The inputs to these bindings are owned by the trusted host. They are never
// taken from an app message. Store.append invokes its predicate synchronously
// at publication and reports success only after the backend commits.
export function createBoardItemIntake({store, recipient, confirm}) {
  const visible = signal => !signal.aborted && document.visibilityState === "visible";
  const historyRequests = new Set();

  async function confirmRequest(kind, signal, gesture) {
    const request = Symbol();
    const approval = await confirm(kind, signal, gesture, request);
    if (!approval) return;
    if (approval.kind === kind && approval.request === request && visible(approval.signal)) return approval;
    approval.finish();
  }

  return Object.freeze({
    bindImage({lifetime, current, capture, gesture}) {
      const approved = new WeakMap(), offers = new WeakSet();
      function readBinding(selectionId) {
        const endpoint = recipient(), selection = current();
        if (!lifetime.aborted && endpoint && typeof selectionId === "string" && selectionId &&
            selection?.selectionId === selectionId && typeof selection.version === "string" && selection.version &&
            Number.isSafeInteger(selection.selectionGeneration) && isGeneration(selection.authorizationGeneration)) {
          return {version:selection.version, recipient:endpoint.image,
            selectionGeneration:selection.selectionGeneration, authorizationGeneration:selection.authorizationGeneration};
        }
      }
      const live = (offer, signal) => {
        const binding = readBinding(offer.selectionId);
        return visible(signal) && binding !== undefined && binding.version === offer.version &&
          binding.selectionGeneration === offer.selectionGeneration &&
          binding.authorizationGeneration === offer.authorizationGeneration &&
          binding.recipient.instance === offer.recipient.instance && binding.recipient.generation === offer.recipient.generation;
      };
      return Object.freeze({
        lifetime, readBinding,
        async confirm(offer, signal) {
          if (offer.kind !== "image-item" || !live(offer, signal) || offers.has(offer)) return;
          offers.add(offer);
          const approval = await confirmRequest("image-item", AbortSignal.any([lifetime, signal]), gesture);
          if (!approval) return;
          let prepared = false;
          try {
            if (!live(offer, approval.signal)) return;
            // The host captures one selected, version-checked PNG after consent.
            const selected = await capture(offer, approval.signal);
            if (selected?.version !== offer.version || !live(offer, approval.signal)) return;
            const checksum = await pngDigest(selected.image);
            if (!checksum || !live(offer, approval.signal)) return;
            const snapshotId = crypto.randomUUID();
            approved.set(offer, {...approval, snapshotId, checksum, source:selected.source});
            prepared = true;
            return Object.freeze({offer, version:offer.version, snapshotId, mediaType:PNG, image:selected.image});
          } finally {
            if (!prepared) approval.finish();
          }
        },
        async deliver(offer, item, claim, signal) {
          const approval = approved.get(offer);
          approved.delete(offer);
          if (!approval) return false;
          try {
            if (!live(offer, signal) || !live(offer, approval.signal) || typeof claim !== "function" ||
                !hasFields(item, ["kind", "snapshotId", "mediaType", "image"]) ||
                item.kind !== "image-item" || item.snapshotId !== approval.snapshotId || item.mediaType !== PNG) return false;
            const image = item.image;
            const checked = await pngDigest(image);
            if (!checked || !approval.checksum.every((byte, index) => byte === checked[index])) return false;
            return await store.append("image-item", approval.snapshotId, image,
              () => live(offer, signal) && live(offer, approval.signal), claim, approval.source);
          } finally {
            approval.finish();
          }
        },
      });
    },
    bindHistory({lifetime, current, gesture}) {
      const approved = new WeakMap();
      const context = () => {
        const target = recipient(), selection = current();
        if (!lifetime.aborted && target && selection) return {...selection, recipient:target.history};
      };
      return Object.freeze({
        current:context,
        async confirm(offer, signal) {
          const before = context();
          if (!before || !sameHistory(before, offer) || !visible(signal) ||
              offer.operation !== "share-history-item" || !boundedText(offer.requestId, 256)) return;
          const request = JSON.stringify([offer.sender.instanceId, offer.sender.generation, offer.requestId]);
          if (historyRequests.has(request) || historyRequests.size >= 2048) return;
          if (!historyMetadata(before.selected)) throw Error("History source metadata is unavailable");
          const source = Object.freeze(Object.fromEntries(HISTORY_SOURCE_KEYS.map(key => [key, before.selected[key]])));
          const expected = Object.freeze({
            kind:"history-text", snapshotId:crypto.randomUUID(), text:before.selected.text, source,
          });
          if (!validHistorySnapshot(expected)) throw Error("Invalid selected history item");
          historyRequests.add(request);
          const granted = await confirmRequest("history-text", AbortSignal.any([lifetime, signal]), gesture);
          if (!granted) return;
          const live = () => {
            const now = context();
            return visible(granted.signal) && sameHistory(now, offer) && now.selected.text === expected.text;
          };
          // The sender will skip commitOnce if the selected body changed during consent.
          let prepared = false;
          try {
            if (!live()) return;
            const approval = Object.freeze({offer, signal:granted.signal});
            approved.set(approval, {expected, finish:granted.finish, live});
            prepared = true;
            return approval;
          } finally {
            if (!prepared) granted.finish();
          }
        },
        async commitOnce(approval, publish) {
          const accepted = approved.get(approval);
          approved.delete(approval);
          if (!accepted) return false;
          const {expected, finish, live} = accepted;
          const claim = () => {
            let appended = false, matches = false;
            const accepted = publish(value => {
              matches = !appended && hasFields(value, ["kind", "source", "text"]) &&
                value.kind === "history-text" && hasFields(value.source, HISTORY_SOURCE_KEYS) &&
                sameSource(value.source, expected.source) && value.text === expected.text;
              appended = true;
            });
            return accepted === true && matches && live();
          };
          try {
            if (typeof publish !== "function") return false;
            return await store.append("history-text", expected.snapshotId,
              new Blob([JSON.stringify(expected)], {type:"application/json"}), live, claim);
          } finally {
            finish();
          }
        },
      });
    },
  });
}
