// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, type Accessor } from "solid-js";

interface Cursor<T> {
  item: Accessor<T | undefined>;
  count: Accessor<number>;
  move: (step: -1 | 1) => T | undefined;
  follow: () => void;
  pin: (target?: T) => void;
}

/** The highlighted item survives provider reordering. Follow the provider again after import. */
export function createCursor<T>(
  list: Accessor<readonly T[]>,
  key: (item: T) => string,
  preferred: Accessor<string | null | undefined> = () => undefined,
): Cursor<T> {
  const [highlight, setHighlight] = createSignal<string | undefined>(undefined);
  const index = createMemo(() => {
    const items = list();
    const selected = highlight();
    const pinned = selected === undefined ? -1 : items.findIndex(item => key(item) === selected);
    if (pinned >= 0) return pinned;
    const current = preferred();
    return current == null ? 0 : Math.max(0, items.findIndex(item => key(item) === current));
  });
  const item = () => list()[index()];
  function focus(target: T | undefined) {
    setHighlight(target === undefined ? undefined : key(target));
  }
  return {
    item,
    count: () => list().length,
    move(step) {
      const items = list();
      const next = items.length ? items[(index() + step + items.length) % items.length] : undefined;
      focus(next);
      return next;
    },
    follow: () => focus(undefined),
    pin: target => focus(target ?? item()),
  };
}

/** Keep the full machine-readable receipt in the value attribute for tools. */
export function receiptText(receipt?: Record<string, unknown> | null): string {
  const file = typeof receipt?.file === "string" ? receipt.file : "";
  if (receipt?.status === "saved") {
    const bytes = typeof receipt.bytes === "number" ? " · " + receipt.bytes + " B" : "";
    return (file ? "Saved to " + file : "Saved") + bytes;
  }
  if (receipt?.status === "conflict") return file ? "Existing file · " + file : "No changes made.";
  if (receipt?.status === "failed") return "Check folder access and available space.";
  if (receipt?.status === "unknown") return "Check Files before exporting again.";
  return "";
}

/** A failed import leaves the candidate available. The user can skip it without losing the others. */
export function createImportCursor(
  available: Accessor<readonly string[] | undefined>,
  imported: Accessor<readonly { name: string }[]>,
  recentImport: Accessor<string | undefined>,
): Cursor<string> & { items: Accessor<readonly string[]>; recent: Accessor<string | undefined> } {
  const candidates = createMemo(() => {
    const known = new Set(imported().map(entry => entry.name));
    return (available() ?? []).filter(path => path && !known.has(path));
  });
  const recent = createMemo(() => {
    const path = recentImport();
    return path && candidates().includes(path) ? path : undefined;
  });
  return { ...createCursor(candidates, path => path, recent), items: candidates, recent };
}

interface Removal {
  pending: Accessor<boolean>;
  ask: () => void;
  cancel: () => void;
  confirm: () => void;
}

/** A confirmation is valid only while the same item is displayed. */
export function createRemoval(
  displayed: Accessor<{ id: string } | undefined>,
  remove: (id: string) => void,
): Removal {
  const [target, setTarget] = createSignal<string | undefined>(undefined);
  const pending = () => target() !== undefined && target() === displayed()?.id;
  const cancel = () => setTarget(undefined);
  return {
    pending,
    cancel,
    ask: () => setTarget(displayed()?.id),
    confirm() {
      const id = target();
      cancel();
      if (id !== undefined && id === displayed()?.id) remove(id);
    },
  };
}
