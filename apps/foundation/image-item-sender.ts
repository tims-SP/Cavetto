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

interface ConfirmedImage {
  readonly offer: ImageOffer;
  /** Version verified against the captured image by the host. */
  readonly version: string;
  readonly snapshotId: string;
  readonly mediaType: "image/png";
  readonly image: Blob;
}

interface ImageDelivery {
  readonly kind: "image-item";
  readonly snapshotId: string;
  readonly mediaType: "image/png";
  readonly image: Blob;
}

interface ImageItemSenderHost {
  readonly lifetime: AbortSignal;
  /** Metadata only. Resolve the authorized object version and exact live Board instance. */
  readBinding(selectionId: string): ImageBinding | undefined;
  /** Independently confirm this exact offer and capture its one verified PNG. */
  confirm(offer: ImageOffer, signal: AbortSignal): Promise<ConfirmedImage | undefined>;
  /**
   * Reverify the captured object at the destination commit. Deliver only to
   * offer.recipient and call claim() at that point, without yielding between
   * a successful claim and delivery. A failed claim forbids delivery.
   */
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
  let pending: AbortController | undefined;
  // An unconfirmed delivery may already have committed. Its ID cannot be sent again.
  const attempted = new Set<string>();

  function retire(reason: "stale" | "cancelled") {
    const old = pending;
    pending = undefined;
    old?.abort(reason);
  }

  return {
    /** Call on every selection action, including clearing or reselecting the same item. */
    select(item?: ImageSelection) {
      selectionGeneration++;
      selection = item && { selectionId: item.selectionId, version: item.version, selectionGeneration };
      retire("stale");
    },
    cancel() {
      retire("cancelled");
    },
    async send(): Promise<SendResult> {
      if (pending) return "busy";
      const selected = selection;
      if (!selected || host.lifetime.aborted) return "stale";

      const controller = new AbortController();
      const signal = AbortSignal.any([controller.signal, host.lifetime]);
      pending = controller;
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
        const current = () => pending === controller && selection === selected && !signal.aborted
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

        // Preserve only the selected immutable contents, never a File name or handle.
        const snapshot = image.slice(0, image.size, mediaType);
        const header = new Uint8Array(await snapshot.slice(0, PNG_HEADER.length).arrayBuffer());
        if (!current()) return retired();
        if (!PNG_HEADER.every((byte, i) => header[i] === byte)) return "invalid-snapshot";
        if (attempted.has(snapshotId)) return "duplicate";
        attempted.add(snapshotId);

        let claimed = false;
        const claim = () => {
          if (claimed || !current()) return false;
          claimed = true;
          return true;
        };
        const delivered = await host.deliver(offer, Object.freeze({
          kind: "image-item", snapshotId, mediaType, image: snapshot,
        }), claim, signal);
        if (delivered && claimed) return "sent";
        return current() ? "unconfirmed" : retired();
      } catch {
        return signal.aborted ? retired() : "unconfirmed";
      } finally {
        if (pending === controller) pending = undefined;
        controller.abort();
      }
    },
  };
}
