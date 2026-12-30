// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import { createImageItemSender } from "../../apps/foundation/image-item-sender.ts";

type SenderHost = Parameters<typeof createImageItemSender>[0];
type Binding = NonNullable<ReturnType<SenderHost["readBinding"]>>;
type Offer = Parameters<SenderHost["confirm"]>[0];
type Gesture = () => boolean;

interface ShareSource extends Binding {
  readonly id: string;
}

interface ShareHost extends Pick<SenderHost, "lifetime" | "deliver"> {
  /** Metadata only. Omit the binding when Images is hidden, access is revoked, or the source is unavailable. */
  readSelection(): ShareSource | undefined;
  /** Apply a checked selection through the existing Images host. Null clears the selection. */
  selectImage(id: string | null): Promise<void>;
  /** Use the direct input gesture for independent confirmation of this exact image. */
  confirm(offer: Offer, signal: AbortSignal, input: { readonly id: string; readonly gesture: Gesture }):
    ReturnType<SenderHost["confirm"]>;
  wake(): void;
}

interface HostEvent {
  readonly phase?: string;
  readonly event_type?: string;
  readonly public_id?: string;
  readonly origin_node_id?: number | null;
}

type ShareOutcome = "sent" | "cancelled" | "unconfirmed";

interface SharingProjection {
  readonly outcome?: ShareOutcome;
  readonly selection?: {
    readonly id: string;
    readonly selectionId: string;
    readonly selectionGeneration: number;
    readonly requestId?: string;
  };
}

interface ImageShareAdapter {
  projection(): SharingProjection | undefined;
  /** Call on scope retirement and before legacy operations that can change the source or binding. */
  invalidate(): void;
  /** Called after the coordinator validates the scene revision, active surface and drained action. */
  dispatch(owner: number, events: readonly HostEvent[], action: unknown, gesture?: Gesture):
    Promise<"legacy" | "handled" | "rejected">;
}

interface Selection {
  readonly source: ShareSource;
  readonly selectionId: string;
}

interface PendingShare {
  readonly selection: Selection;
  readonly requestId: string;
  readonly gesture: Gesture;
}

const IMAGES_OWNER = 5;
const SELECT_BUTTON = /^image-(?:select|prev|next|favorites|hidden-library|collection-clear|(?:collection-list-)?pick-\d+)$/;

function directClick(events: readonly HostEvent[]): string | undefined {
  const [event] = events;
  if (events.length === 1 && event?.phase === "target" && event.event_type === "click" && event.origin_node_id == null) {
    return event.public_id;
  }
}

function hasFields(action: Readonly<Record<string, unknown>>, ...fields: readonly string[]): boolean {
  return Object.keys(action).length === fields.length && fields.every(field => Object.hasOwn(action, field));
}

function sameSource(source: ShareSource | undefined, bound: ShareSource): boolean {
  return source !== undefined && source.id === bound.id && source.version === bound.version
    && source.recipient.instance === bound.recipient.instance && source.recipient.generation === bound.recipient.generation
    && source.authorizationGeneration === bound.authorizationGeneration;
}

/** One adapter per mounted Images VM. The existing sender owns consent and single-use delivery. */
export function createImageShareAdapter(host: ShareHost): ImageShareAdapter {
  let generation = 0;
  let selecting = false;
  let selected: Selection | undefined;
  let pending: PendingShare | undefined;
  let outcome: ShareOutcome | undefined;

  function readSource(): ShareSource | undefined {
    return selecting || host.lifetime.aborted ? undefined : host.readSelection();
  }

  const sender = createImageItemSender({
    lifetime: host.lifetime,
    readBinding(selectionId) {
      const current = selected;
      if (current?.selectionId === selectionId && sameSource(readSource(), current.source)) return current.source;
    },
    async confirm(offer, signal) {
      const operation = pending;
      if (operation?.selection.selectionId === offer.selectionId) {
        return host.confirm(offer, signal, { id: operation.selection.source.id, gesture: operation.gesture });
      }
    },
    deliver: host.deliver.bind(host),
  });

  function invalidate() {
    if (!selected) return;
    selected = undefined;
    pending = undefined;
    outcome = undefined;
    sender.select();
  }
  host.lifetime.addEventListener("abort", invalidate, { once: true });

  function currentSelection(): Selection | undefined {
    const source = readSource();
    if (selected && sameSource(source, selected.source)) return selected;
    invalidate();
    if (source) {
      const { id, version, authorizationGeneration, recipient } = source;
      const selectionId = crypto.randomUUID();
      const binding = { id, version, authorizationGeneration,
        recipient: { instance: recipient.instance, generation: recipient.generation } };
      selected = { source: binding, selectionId };
      sender.select({ selectionId, version });
    }
    return selected;
  }

  return {
    projection() {
      if (host.lifetime.aborted) return;
      const current = currentSelection();
      if (!current) return {};
      return {
        selection: { id: current.source.id, selectionId: current.selectionId,
          selectionGeneration: generation, ...(pending && { requestId: pending.requestId }) },
        ...(outcome && { outcome }),
      };
    },
    invalidate,
    async dispatch(owner, events, request, gesture) {
      if (!request || typeof request !== "object" || Array.isArray(request)) return "legacy";
      const action: Readonly<Record<string, unknown>> = { ...request };
      const name = action.action;
      if (name === "images_select" && !Object.hasOwn(action, "selectionGeneration")) {
        if (owner === IMAGES_OWNER) invalidate();
        return "legacy";
      }
      if (name !== "images_select" && name !== "images_share_item" && name !== "images_cancel_share") return "legacy";
      const button = directClick(events);
      if (owner !== IMAGES_OWNER || !button || selecting || host.lifetime.aborted) return "rejected";

      if (name === "images_select") {
        const { id, selectionGeneration } = action;
        if (!hasFields(action, "action", "id", "selectionGeneration") || !SELECT_BUTTON.test(button)
          || !(id === null || (typeof id === "string" && id.length > 0))
          || typeof selectionGeneration !== "number" || !Number.isSafeInteger(selectionGeneration)
          || selectionGeneration <= generation) return "rejected";
        generation = selectionGeneration;
        selecting = true;
        invalidate();
        try {
          await host.selectImage(id);
        } finally {
          selecting = false;
        }
        return "handled";
      }

      const current = currentSelection();
      if (!current || action.selectionId !== current.selectionId || action.selectionGeneration !== generation) return "rejected";
      const key = generation + "-" + current.selectionId;
      if (name === "images_cancel_share") {
        if (!pending || action.requestId !== pending.requestId || button !== "image-share-board-cancel-" + key + "-" + pending.requestId
          || !hasFields(action, "action", "selectionId", "selectionGeneration", "requestId")) return "rejected";
        const operation = pending;
        if (sender.cancel() && pending === operation) {
          pending = undefined;
          outcome = "cancelled";
        }
        return "handled";
      }
      if (pending || typeof gesture !== "function" || button !== "image-share-board-" + key
        || !hasFields(action, "action", "selectionId", "selectionGeneration")) return "rejected";
      const operation = { selection: current, requestId: crypto.randomUUID(), gesture };
      pending = operation;
      outcome = undefined;
      // Return control while the trusted confirmation is open, so cancellation can dispatch.
      void sender.send().then(result => {
        if (pending !== operation) return;
        pending = undefined;
        if (host.lifetime.aborted) return;
        if (currentSelection() === operation.selection) {
          outcome = result === "sent" || result === "cancelled" ? result : "unconfirmed";
        }
        host.wake();
      });
      return "handled";
    },
  };
}
