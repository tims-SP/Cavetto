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

export function receiveFilesTextSnapshot(
  delivery: unknown,
  store: FilesTextSnapshotStore,
): FilesTextSnapshotReceipt {
  if (delivery === null || typeof delivery !== "object" || Array.isArray(delivery)) {
    return { status: "rejected", reason: "invalid-snapshot" };
  }

  const fields = delivery as Record<string, unknown>;
  if (Object.keys(fields).length !== 3 || !Object.hasOwn(fields, "kind") ||
      !Object.hasOwn(fields, "snapshotId") || !Object.hasOwn(fields, "text")) {
    return { status: "rejected", reason: "invalid-snapshot" };
  }
  const { kind, snapshotId, text } = fields;
  if (kind !== "file-text" || typeof snapshotId !== "string" || snapshotId.length === 0 ||
      typeof text !== "string") {
    return { status: "rejected", reason: "invalid-snapshot" };
  }

  return store.transact(snapshotId, (previous, insert) => {
    if (previous !== undefined) {
      if (previous.text !== text) return { status: "rejected", reason: "snapshot-conflict" };
    } else {
      insert({ kind, snapshotId, text });
    }
    return { status: "received", snapshotId };
  });
}
