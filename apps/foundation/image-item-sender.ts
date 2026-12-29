// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md

type Generation = string | number;

interface ImageSelection {
  readonly selectionId: string;
  readonly version: string;
}

interface ImageRecipient {
  readonly instance: object;
  readonly generation: Generation;
}

interface ImageBinding {
  readonly version: string;
  readonly recipient: ImageRecipient;
  readonly authorizationGeneration: Generation;
}

interface ImageOffer extends ImageSelection, ImageBinding {
  readonly kind: "image-item";
  readonly selectionGeneration: number;
}

interface Snapshot {
  readonly snapshotId: string;
  readonly mediaType: "image/png";
  readonly image: Blob;
}

interface ConfirmedImage extends Snapshot {
  readonly offer: ImageOffer;
  readonly version: string;
}

interface ImageDelivery extends Snapshot {
  readonly kind: "image-item";
}

interface ImageItemSenderHost {
  readonly lifetime: AbortSignal;
  /** Only authorized version and live Board metadata. */
  readBinding(selectionId: string): ImageBinding | undefined;
  /** Confirm this offer and verify the captured PNG version. */
  confirm(offer: ImageOffer, signal: AbortSignal): Promise<ConfirmedImage | undefined>;
  /** At commit recheck the snapshot and call claim(). Only on success,
   * deliver to offer.recipient without yielding. Cancellation ends at claim. */
  deliver(offer: ImageOffer, item: ImageDelivery, claim: () => boolean, signal: AbortSignal): Promise<boolean>;
}

type SendResult = "sent" | "busy" | "cancelled" | "stale" | "invalid-snapshot" | "duplicate" | "unconfirmed";

const PNG_HEADER = [137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82];
const IMAGE_LIMIT = 48 * 1024 * 1024;

function sameBinding(current: ImageBinding | undefined, offer: ImageOffer): boolean {
  return current !== undefined && current.version === offer.version
    && current.authorizationGeneration === offer.authorizationGeneration
    && current.recipient.instance === offer.recipient.instance
    && current.recipient.generation === offer.recipient.generation;
}

/** One sender for the lifetime of a mounted Images instance. */
export function createImageItemSender(host: ImageItemSenderHost) {
  let selectionGeneration = 0;
  let selection: (ImageSelection & { readonly selectionGeneration: number }) | undefined;
  let pending: { controller: AbortController; claimed: boolean } | undefined;
  // Even unconfirmed deliveries consume the ID.
  const attempted = new Set<string>();

  function retire(reason: "stale" | "cancelled") {
    const old = pending;
    pending = undefined;
    old?.controller.abort(reason);
  }

  return {
    /** Include clearing and reselecting the same item. */
    select(item?: ImageSelection) {
      selectionGeneration++;
      selection = item && { selectionId: item.selectionId, version: item.version, selectionGeneration };
      retire("stale");
    },
    cancel() {
      if (!pending || pending.claimed) return false;
      retire("cancelled");
      return true;
    },
    async send(): Promise<SendResult> {
      if (pending) return "busy";
      const selected = selection;
      if (!selected || host.lifetime.aborted) return "stale";

      const controller = new AbortController();
      const signal = AbortSignal.any([controller.signal, host.lifetime]);
      const operation = { controller, claimed: false };
      pending = operation;
      const retired = () => controller.signal.reason === "cancelled" ? "cancelled" : "stale";
      try {
        const binding = host.readBinding(selected.selectionId);
        if (!binding || binding.version !== selected.version) return "stale";
        const offer = Object.freeze({
          kind: "image-item" as const,
          ...selected,
          authorizationGeneration: binding.authorizationGeneration,
          recipient: Object.freeze({
            instance: binding.recipient.instance,
            generation: binding.recipient.generation,
          }),
        });
        const current = () => pending === operation && selection === selected && !signal.aborted
          && sameBinding(host.readBinding(selected.selectionId), offer);
        if (!current()) return retired();

        const confirmed = await host.confirm(offer, signal);
        if (!current()) return retired();
        if (!confirmed) return "cancelled";
        const { image, mediaType, snapshotId } = confirmed;
        if (confirmed.offer !== offer || typeof snapshotId !== "string" || !/^[A-Za-z0-9_-]{1,256}$/.test(snapshotId)
          || mediaType !== "image/png" || !(image instanceof Blob) || image.type !== mediaType
          || image.size <= PNG_HEADER.length || image.size > IMAGE_LIMIT) return "invalid-snapshot";
        if (confirmed.version !== offer.version) return "stale";

        // Strip the File name and handle.
        const snapshot = image.slice(0, image.size, mediaType);
        const header = new Uint8Array(await snapshot.slice(0, PNG_HEADER.length).arrayBuffer());
        if (!current()) return retired();
        if (!PNG_HEADER.every((byte, i) => header[i] === byte)) return "invalid-snapshot";
        if (attempted.has(snapshotId)) return "duplicate";
        attempted.add(snapshotId);

        const claim = () => {
          if (operation.claimed || !current()) return false;
          operation.claimed = true;
          return true;
        };
        const delivered = await host.deliver(offer, Object.freeze({
          kind: "image-item", snapshotId, mediaType, image: snapshot,
        }), claim, signal);
        if (delivered && operation.claimed) return "sent";
        return current() ? "unconfirmed" : retired();
      } catch {
        return signal.aborted ? retired() : "unconfirmed";
      } finally {
        if (pending === operation) pending = undefined;
        controller.abort();
      }
    },
  };
}
