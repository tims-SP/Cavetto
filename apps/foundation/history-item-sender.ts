// Spec: docs/rfcs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md §5.5 (D12)
interface Endpoint {
  readonly instanceId: string;
  readonly generation: string;
}

export interface HistoryOrigin {
  readonly sourceId: string;
  readonly itemId: string;
  readonly objectVersion: string;
  /** Timestamp of the source entry in Unix epoch milliseconds. */
  readonly capturedAt: number;
  readonly ownerId: string;
  /** State recorded by the source. Authorization is checked separately. */
  readonly state: string;
}

interface HistorySelection extends HistoryOrigin {
  readonly kind: "history-text";
  readonly selectionId: string;
  readonly text: string;
}

interface HistoryShareContext {
  readonly sender: Endpoint;
  readonly recipient: Endpoint;
  readonly grantGeneration: string;
  readonly selected: HistorySelection;
}

export interface HistoryShareOffer {
  readonly operation: "share-history-item";
  readonly requestId: string;
  readonly sender: Endpoint;
  readonly recipient: Endpoint;
  readonly grantGeneration: string;
  readonly selection: HistoryOrigin & { readonly selectionId: string };
}

export interface HistoryTextSnapshot {
  readonly kind: "history-text";
  readonly source: HistoryOrigin;
  readonly text: string;
}

interface HistoryShareApproval {
  readonly offer: Omit<HistoryShareOffer, "operation"> & {readonly operation: string};
  readonly signal: AbortSignal;
}

export interface HistoryHandoff {
  /** Read the active endpoints and one already-selected, authorized row. */
  current(): HistoryShareContext | undefined;
  /** Run the host's explicit confirmation for this offer. The offer has no body. */
  confirm(offer: HistoryShareOffer, signal: AbortSignal): Promise<HistoryShareApproval | undefined>;
  /**
   * Consume the host approval and request ID once, in the bound recipient's
   * transaction. Invoke publish synchronously at commit and report true only
   * after the single append commits. A declined callback performs no append.
   */
  commitOnce(approval: HistoryShareApproval,
    publish: (append: (snapshot: HistoryTextSnapshot) => void) => boolean): Promise<boolean>;
}

type Result = "delivered" | "declined" | "stale" | "unavailable" | "unconfirmed";

function sameEndpoint(a: Endpoint, b: Endpoint): boolean {
  return a.instanceId === b.instanceId && a.generation === b.generation;
}

function sameSelection(a: HistoryShareOffer["selection"], b: HistoryShareOffer["selection"]): boolean {
  return a.sourceId === b.sourceId && a.itemId === b.itemId
    && a.objectVersion === b.objectVersion && a.selectionId === b.selectionId
    && a.capturedAt === b.capturedAt && a.ownerId === b.ownerId && a.state === b.state;
}

export async function shareSelectedHistoryItem(
  request: { readonly requestId: string; readonly selectionId: string; readonly recipient: Endpoint },
  handoff: HistoryHandoff,
  signal: AbortSignal,
): Promise<Result> {
  if (signal.aborted || !request.requestId || !request.selectionId) return "stale";
  let current: HistoryShareContext | undefined;
  try {
    current = handoff.current();
  } catch {
    return "unavailable";
  }
  const selected = current?.selected;
  if (!current || selected?.kind !== "history-text" || selected.selectionId !== request.selectionId
    || !sameEndpoint(current.recipient, request.recipient) || !selected.sourceId || !selected.itemId
    || !selected.objectVersion || !Number.isSafeInteger(selected.capturedAt) || selected.capturedAt < 0
    || typeof selected.ownerId !== "string" || !selected.ownerId || typeof selected.state !== "string" || !selected.state
    || !current.grantGeneration || !current.sender.instanceId || !current.sender.generation
    || !current.recipient.instanceId || !current.recipient.generation || !selected.text
    || /[\uD800-\uDFFF]/u.test(selected.text)) return "stale";

  const {sourceId, itemId, objectVersion, capturedAt, ownerId, state, selectionId, text} = selected;
  const source = Object.freeze({sourceId, itemId, objectVersion, capturedAt, ownerId, state});
  const offer: HistoryShareOffer = Object.freeze({
    operation: "share-history-item", requestId: request.requestId,
    sender: Object.freeze({instanceId: current.sender.instanceId, generation: current.sender.generation}),
    recipient: Object.freeze({instanceId: current.recipient.instanceId, generation: current.recipient.generation}),
    grantGeneration: current.grantGeneration, selection: Object.freeze({...source, selectionId}),
  });
  function isCurrent(): boolean {
    if (signal.aborted) return false;
    const live = handoff.current();
    return live !== undefined && sameEndpoint(live.sender, offer.sender) && sameEndpoint(live.recipient, offer.recipient)
      && live.grantGeneration === offer.grantGeneration && live.selected.kind === "history-text"
      && sameSelection(live.selected, offer.selection) && live.selected.text === text;
  }

  const confirmation = new AbortController();
  let published = false;
  let open = false;
  try {
    const approval = await handoff.confirm(offer, AbortSignal.any([signal, confirmation.signal]));
    if (!isCurrent()) return "stale";
    if (!approval) return "declined";
    const isApproved = () => {
      const binding = approval.offer;
      return !approval.signal.aborted && binding.operation === offer.operation && binding.requestId === offer.requestId
        && binding.grantGeneration === offer.grantGeneration && sameSelection(binding.selection, offer.selection)
        && sameEndpoint(binding.sender, offer.sender) && sameEndpoint(binding.recipient, offer.recipient);
    };
    if (!isApproved()) return "stale";

    open = true;
    const committed = await handoff.commitOnce(approval, append => {
      if (!open || published || !isApproved() || !isCurrent()) return false;
      published = true;
      append(Object.freeze({kind: "history-text", source, text}));
      return true;
    });
    if (committed && published) return "delivered";
    return published ? "unconfirmed" : "stale";
  } catch {
    // A lost acknowledgement does not authorize a resend.
    if (published) return "unconfirmed";
    return signal.aborted ? "stale" : "unavailable";
  } finally {
    open = false;
    // A selection can change after approval, before commitOnce consumes it.
    confirmation.abort();
  }
}
