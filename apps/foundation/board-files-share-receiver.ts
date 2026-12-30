// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import { boardByteLength } from "./board-document.ts";

/** Caller: the trusted local Host after confirming the selected text export. */
export interface FilesTextSnapshot {
  readonly kind: "file-text";
  readonly snapshotId: string;
  readonly text: string;
}

export type FilesTextSnapshotReceipt =
  | { readonly status: "received"; readonly snapshotId: string }
  | { readonly status: "rejected"; readonly reason: "invalid-snapshot" | "snapshot-conflict" };

export interface FilesTextSnapshotStore {
  /**
   * Serialize the lookup and insertion for this snapshot ID in the current
   * Board's receiver store. The insert callback must preserve existing rows.
   */
  transact(
    snapshotId: string,
    receive: (previous: FilesTextSnapshot | undefined, insert: (snapshot: FilesTextSnapshot) => void) =>
      FilesTextSnapshotReceipt,
  ): FilesTextSnapshotReceipt;
}

function snapshotFields(value: unknown): value is FilesTextSnapshot {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const fields = value as Record<string, unknown>;
  return Object.keys(fields).length === 3 && Object.hasOwn(fields, "kind") &&
    Object.hasOwn(fields, "snapshotId") && Object.hasOwn(fields, "text") &&
    fields.kind === "file-text" && typeof fields.snapshotId === "string" &&
    fields.snapshotId.length > 0 && typeof fields.text === "string";
}

export function receiveFilesTextSnapshot(
  delivery: unknown,
  store: FilesTextSnapshotStore,
): FilesTextSnapshotReceipt {
  if (!snapshotFields(delivery)) return { status: "rejected", reason: "invalid-snapshot" };
  const { kind, snapshotId, text } = delivery;
  return store.transact(snapshotId, (previous, insert) => {
    if (previous !== undefined) {
      if (previous.text !== text) return { status: "rejected", reason: "snapshot-conflict" };
    } else {
      insert({ kind, snapshotId, text });
    }
    return { status: "received", snapshotId };
  });
}

/** The Board numbers the first accepted occurrence of each snapshot in storage order. */
export function sharedTextRows(deliveries: readonly unknown[]) {
  const received = new Map<string, FilesTextSnapshot>();
  for (const snapshot of deliveries) {
    receiveFilesTextSnapshot(snapshot, { transact(id, apply) {
      return apply(received.get(id), value => received.set(id, value));
    } });
  }
  return [...received.values()];
}

/** Recheck a prior receipt after another copy was removed or replaced. */
export function sharedTextOrdinal(rows: readonly FilesTextSnapshot[], id: string, text: string): number | undefined {
  const matches = rows.filter(row => row.snapshotId === id);
  if (matches.length !== 1 || matches[0]?.text !== text) return;
  return sharedTextRows(rows).findIndex(row => row.snapshotId === id) + 1 || undefined;
}

export const SHARED_TEXT_COUNT = 32;
export const SHARED_TEXT_BYTES = 256 * 1024;

interface BoardFilesDocument {
  readonly version: 1;
  readonly snapshots: readonly FilesTextSnapshot[];
}

export type BoardFilesResult =
  | { status: "ready"; rows: readonly FilesTextSnapshot[] }
  | { status: "received"; ordinal: number; next: BoardFilesDocument }
  | { status: "removed"; next: BoardFilesDocument }
  | { status: "invalid" | "duplicate" | "full" | "too-large" };

function record(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function validId(id: string): boolean {
  return /^[a-f0-9-]{36}$/.test(id);
}

function storedRows(previous: unknown): readonly FilesTextSnapshot[] | undefined {
  if (!record(previous) || Object.keys(previous).length !== 2 ||
      !Object.hasOwn(previous, "version") || previous.version !== 1 ||
      !Object.hasOwn(previous, "snapshots") || !Array.isArray(previous.snapshots) ||
      previous.snapshots.length > SHARED_TEXT_COUNT) return;
  for (const row of previous.snapshots) {
    if (!snapshotFields(row) || !validId(row.snapshotId)) return;
  }
  if (boardByteLength(JSON.stringify(previous)) > SHARED_TEXT_BYTES) return;
  return previous.snapshots;
}

/**
 * Plan a private Board document. The host binds an append to the approved
 * file, or a removal to one reviewed copy. Commit against the same document
 * and permission generation before publishing either result.
 */
export function boardFileText(request: unknown): BoardFilesResult {
  if (!record(request) || Object.keys(request).some(key =>
      key !== "previous" && key !== "append" && key !== "remove")) {
    return { status: "invalid" };
  }
  const rows = Object.hasOwn(request, "previous") ? storedRows(request.previous) : [];
  if (!rows) return { status: "invalid" };
  if (Object.hasOwn(request, "remove")) {
    if (!Object.hasOwn(request, "previous") || Object.hasOwn(request, "append")) {
      return { status: "invalid" };
    }
    const { remove } = request;
    if (!record(remove) || Object.keys(remove).length !== 1 ||
        !Object.hasOwn(remove, "snapshotId")) return { status: "invalid" };
    const { snapshotId } = remove;
    if (typeof snapshotId !== "string" || !validId(snapshotId)) return { status: "invalid" };
    // A repeated ID cannot identify which physical copy was reviewed.
    const snapshots = rows.filter(row => row.snapshotId !== snapshotId);
    if (rows.length - snapshots.length !== 1) return { status: "invalid" };
    return { status: "removed", next: { version: 1, snapshots } };
  }
  if (!Object.hasOwn(request, "append")) return { status: "ready", rows };
  const { append } = request;
  if (!record(append) || Object.keys(append).length !== 2 ||
      !Object.hasOwn(append, "snapshotId") || !Object.hasOwn(append, "text")) return { status: "invalid" };
  const snapshot = { kind: "file-text", snapshotId: append.snapshotId, text: append.text };
  if (!snapshotFields(snapshot) || !validId(snapshot.snapshotId)) return { status: "invalid" };
  // A new confirmation requires a fresh ID even for identical text.
  // Replaying existing rows for display is idempotent in sharedTextRows.
  if (rows.some(row => row.snapshotId === snapshot.snapshotId)) return { status: "duplicate" };
  if (rows.length >= SHARED_TEXT_COUNT) return { status: "full" };
  const next: BoardFilesDocument = { version: 1, snapshots: [...rows, snapshot] };
  if (boardByteLength(JSON.stringify(next)) > SHARED_TEXT_BYTES) return { status: "too-large" };
  return { status: "received", ordinal: sharedTextRows(next.snapshots).length, next };
}
