// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, flush, type Accessor } from "solid-js";

interface Cursor<T> {
  item: Accessor<T | undefined>;
  count: Accessor<number>;
  neighbor: (step: -1 | 1) => T | undefined;
  move: (step: -1 | 1) => T | undefined;
  follow: () => void;
  pin: (target?: T) => void;
}

/** Shelves and playlists remember a temporarily missing pin. */
export function createCursor<T>(
  list: Accessor<readonly T[]>,
  key: (item: T) => string,
  preferred: Accessor<string | null | undefined> = () => undefined,
  pin: "remember" | "listed" = "remember",
  onFocus?: (target: T | undefined) => void,
): Cursor<T> {
  const [highlight, setHighlight] = createSignal<string | undefined>(id =>
    pin === "remember" || list().some(item => key(item) === id) ? id : undefined);
  const index = createMemo(() => {
    const items = list();
    const find = (id?: string | null) => id == null ? -1 : items.findIndex(item => key(item) === id);
    const chosen = find(highlight());
    return chosen < 0 ? Math.max(0, find(preferred())) : chosen;
  });
  const item = () => list()[index()];
  function neighbor(step: -1 | 1) {
    const items = list();
    return items.length ? items[(index() + step + items.length) % items.length] : undefined;
  }
  function focus(target: T | undefined) {
    setHighlight(target === undefined ? undefined : key(target));
    onFocus?.(target);
  }
  return {
    item,
    count: () => list().length,
    neighbor,
    move(step) {
      const next = neighbor(step);
      focus(next);
      return next;
    },
    follow: () => focus(undefined),
    pin: target => focus(target ?? item()),
  };
}

/** Expose only bounded export metadata, never provider errors or host paths. */
export function publicMediaReceipt(receipt?: Record<string, unknown> | null): Record<string, unknown> {
  const result: Record<string, unknown> = {};
  if (!receipt) return result;
  // A damaged index can contain arrays or objects instead of labels.
  // Never coerce stored values or pass their contents to the visible receipt.
  const { status, reason } = receipt;
  if (typeof status === "string" && ["saved", "conflict", "failed", "unknown"].includes(status)) {
    result.status = status;
  }
  if (typeof receipt.file === "string" && /^(?:Documents\/images\/image-[0-9a-f]{16}\.png|Documents\/books\/excerpt-[0-9a-f]{12}\.md)$/.test(receipt.file)) {
    result.file = receipt.file;
  }
  if (typeof receipt.bytes === "number" && Number.isSafeInteger(receipt.bytes) && receipt.bytes >= 0) result.bytes = receipt.bytes;
  for (const key of ["sha256", "copyDigest"]) {
    if (typeof receipt[key] === "string" && /^[0-9a-f]{64}$/.test(receipt[key])) result[key] = receipt[key];
  }
  if (typeof receipt.copyFor === "string" && /^[0-9a-f]{16}$/.test(receipt.copyFor)) result.copyFor = receipt.copyFor;
  if (receipt.warning === "index_update_failed") result.warning = receipt.warning;
  if (status === "unknown" && reason === "prior_export_unverified") result.reason = reason;
  if (typeof reason === "string" && [
    "source_unavailable", "write_failed", "image already imported", "book already imported",
    "The destination could not be written.",
  ].includes(reason)) result.reason = reason;
  return result;
}

export function receiptText(receipt?: Record<string, unknown> | null): string {
  const { status, file, bytes, reason } = publicMediaReceipt(receipt);
  if (status === "saved") {
    return (file ? "Saved to " + file : "Saved") + (typeof bytes === "number" ? " · " + bytes + " B" : "");
  }
  if (status === "conflict") return file ? "Existing file · " + file : "No changes made.";
  if (status === "failed") return reason === "source_unavailable"
    ? "Restore the original image or remove the entry and import it again."
    : "Check folder access and available space.";
  if (status === "unknown" && reason === "prior_export_unverified") {
    return "The earlier export was saved. The current file has changed or is unavailable.";
  }
  if (status === "unknown") return "Check Files before exporting again.";
  return "";
}

/** A failed import leaves the candidate available. The user can skip it without losing the others. */
export function createImportCursor(
  available: Accessor<readonly string[] | undefined>,
  imported: Accessor<readonly { name: string }[]>,
  recentImport: Accessor<string | undefined>,
  onChoose?: (path: string | undefined) => void,
): Cursor<string> & { items: Accessor<readonly string[]>; recent: Accessor<string | undefined> } {
  const candidates = createMemo(() => {
    const known = new Set(imported().map(entry => entry.name));
    return (available() ?? []).filter(path => path && !known.has(path));
  });
  const recent = createMemo(() => {
    const path = recentImport();
    return path && candidates().includes(path) ? path : undefined;
  });
  const cursor = createCursor(candidates, path => path, recent, "listed", path => onChoose?.(path ?? recent()));
  return { ...cursor, items: candidates, recent };
}

interface Removal {
  pending: Accessor<boolean>;
  ask: () => void;
  cancel: () => void;
  confirm: () => void;
}

/** A confirmation belongs to one uninterrupted display of the same item.
 * Reordering the library or repainting a thumbnail does not change the target. */
export function createRemoval(
  displayed: Accessor<{ id: string; name: string } | undefined>,
  remove: (id: string) => void,
  ...context: Accessor<string | null | undefined>[]
): Accessor<Removal> {
  const target = createMemo(() => {
    const item = displayed();
    return item && JSON.stringify([item.id, item.name, ...context.map(read => read())]);
  });
  const active: Accessor<Removal> = createMemo(() => {
    const key = target();
    const [pending, setPending] = createSignal(false);
    const control: Removal = {
      pending,
      cancel: () => setPending(false),
      ask() {
        flush();
        if (key && active() === control) setPending(true);
      },
      confirm() {
        flush();
        if (active() !== control || !pending()) return;
        const item = displayed();
        setPending(false);
        if (item) remove(item.id);
      },
    };
    return control;
  });
  return active;
}
