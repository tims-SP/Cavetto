// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, type Accessor } from "solid-js";
import { registerMessages, t } from "./i18n.ts";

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
    const saved = file ? t("Saved to {file}", { file }) : t("Saved");
    return typeof receipt.bytes === "number"
      ? t("{saved} · {bytes} B", { saved, bytes: receipt.bytes })
      : saved;
  }
  if (receipt?.status === "conflict") {
    return file ? t("Existing file · {file}", { file }) : t("No changes made.");
  }
  if (receipt?.status === "failed") return t("Check folder access and available space.");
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

registerMessages("zh-CN", {
  "Saved": "已保存",
  "Saved to {file}": "已保存至 {file}",
  "{saved} · {bytes} B": "{saved} · {bytes} 字节",
  "Existing file · {file}": "已有文件 · {file}",
  "No changes made.": "未作任何更改。",
  "Check folder access and available space.": "请检查文件夹访问权限和可用空间。",
});
