// Spec: docs/product/features/FTR-ECO-003-article-save.md
// The page runs the same Board rules as the application. A confirmation
// callback must not dispatch into a provider outside the Worker turn queue.
import { boardFileText } from "../../apps/foundation/board-files-share-receiver.ts";
export { sharedTextOrdinal } from "../../apps/foundation/board-files-share-receiver.ts";
export { filesBoardMessage } from "../../apps/foundation/files-board-share.ts";

export function readBoardFiles(previous: unknown) {
  const result = boardFileText(previous === undefined ? {} : { previous });
  if (result.status !== "ready") throw Error("Invalid Board file snapshot store");
  return result.rows;
}

/** The host accepts only the exact removal the user reviewed on Board. */
export function prepareBoardRemoval(previous: unknown, snapshotId: string) {
  const checked = boardFileText({ previous });
  if (checked.status !== "ready") return { status: "invalid" } as const;
  const rows = checked.rows;
  const remaining = rows.filter(row => row.snapshotId !== snapshotId);
  if (remaining.length !== rows.length - 1) return { status: "invalid" } as const;
  const before = JSON.stringify(previous);
  const expected = JSON.stringify(remaining);
  const result = boardFileText({ previous, remove: { snapshotId } });
  if (result.status !== "removed" || Object.keys(result).length !== 2) throw Error("Missing Board removal");
  const { next } = result;
  if (JSON.stringify(previous) !== before || next.version !== 1 || Object.keys(next).length !== 2 ||
      JSON.stringify(next.snapshots) !== expected) throw Error("Unexpected Board file removal");
  return result;
}

/** Validate the effect independently of the application's quota and numbering rules. */
export function prepareBoardShare(previous: unknown, snapshotId: string, text: string) {
  const rows = previous === undefined ? [] :
    previous && typeof previous === "object" && "snapshots" in previous ? previous.snapshots : null;
  if (!Array.isArray(rows)) throw Error("Missing Board file snapshots");
  const before = JSON.stringify(rows);
  const append = { snapshotId, text };
  const result = boardFileText(previous === undefined ? { append } : { previous, append });
  if (result.status === "ready" || result.status === "removed") throw Error("Missing Board append");
  if (result.status !== "received") return result;
  const { next } = result;
  const last = next.snapshots.at(-1);
  if (next.version !== 1 || Object.keys(next).length !== 2 ||
      !last || last.kind !== "file-text" || last.snapshotId !== snapshotId || last.text !== text ||
      Object.keys(last).length !== 3 || JSON.stringify(next.snapshots.slice(0, -1)) !== before ||
      rows.some(row => row.snapshotId === snapshotId)) throw Error("Unexpected Board file change");
  return result;
}
