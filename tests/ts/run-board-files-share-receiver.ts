import assert from "node:assert/strict";
import { test } from "node:test";
import {
  receiveFilesTextSnapshot,
  type FilesTextShareAuthority,
  type FilesTextShareOffer,
  type FilesTextShareTransaction,
  type ReceivedFilesTextSnapshot,
} from "../../apps/foundation/board-files-share-receiver.ts";
import {
  readBoardDocument,
  writeBoardDocument,
  type BoardDocument,
} from "../../apps/foundation/board-document.ts";

const fileA = { resourceRef: "selected-a", objectVersion: "a-1" };
const fileB = { resourceRef: "selected-b", objectVersion: "b-1" };
const offer = {
  requestId: "share-a",
  approvalId: "approval-a",
  source: fileA,
  sender: { id: "installed-files", generationId: "files-1" },
  board: { id: "installed-board", generationId: "board-1" },
} satisfies FilesTextShareOffer;
const approved = { ...offer, purpose: "share-text", active: true } as const;
const selectedSnapshot = { source: fileA, text: "confirmed A\r\n📚", privateNote: "private annotation" };
const priorSnapshot: ReceivedFilesTextSnapshot = {
  requestId: "prior-share", source: { resourceRef: "prior-file", objectVersion: "prior-1" }, text: "retained snapshot",
};

function fixture(overrides: Partial<Omit<FilesTextShareTransaction, "commit">> = {}) {
  const stored: ReceivedFilesTextSnapshot[] = [priorSnapshot];
  let commitCalls = 0;
  const authority: FilesTextShareAuthority = {
    withShareTransaction(requestId, receive) {
      assert.equal(requestId, offer.requestId);
      return receive({
        cancelled: false,
        approval: approved,
        sender: offer.sender,
        board: offer.board,
        selectedFile: fileA,
        confirmedSnapshot: selectedSnapshot,
        ...overrides,
        commit(snapshot) {
          commitCalls++;
          if (stored.some((entry) => entry.requestId === snapshot.requestId)) return "already-received";
          stored.push(snapshot);
          return "stored";
        },
      });
    },
  };
  return { authority, stored, commitCalls: () => commitCalls };
}

function assertRejected(
  reason: "cancelled" | "not-authorized" | "stale-installation" | "stale-selection",
  overrides: Partial<Omit<FilesTextShareTransaction, "commit">>,
  request: FilesTextShareOffer = offer,
) {
  const { authority, stored, commitCalls } = fixture(overrides);
  assert.deepEqual(receiveFilesTextSnapshot(request, authority), { status: "rejected", reason });
  assert.equal(commitCalls(), 0);
  assert.deepEqual(stored, [priorSnapshot]);
}

test("receives only confirmed text from the selected A version and binds its receipt", () => {
  const { authority, stored, commitCalls } = fixture();
  assert.deepEqual(receiveFilesTextSnapshot(offer, authority), {
    status: "received", receipt: { requestId: offer.requestId, source: fileA },
  });
  assert.deepEqual(stored, [priorSnapshot, { requestId: offer.requestId, source: fileA, text: selectedSnapshot.text }]);
  assert.equal(commitCalls(), 1);
  assert.deepEqual(receiveFilesTextSnapshot(offer, authority), { status: "rejected", reason: "already-received" });
  assert.equal(stored.length, 2);
});

test("does not substitute B for A, including when only the confirmed snapshot is mismatched", () => {
  assertRejected("stale-selection", { selectedFile: fileB });
  assertRejected("stale-selection", { confirmedSnapshot: { source: fileB, text: "confirmed B" } });
  assertRejected("stale-selection", {}, { ...offer, source: fileB });
});

test("a newer version of A cannot use A's old approval", () => {
  const revisedA = { ...fileA, objectVersion: "a-2" };
  assertRejected("stale-selection", {
    selectedFile: revisedA, confirmedSnapshot: { source: revisedA, text: "new version of A" },
  });
});

test("with same-title A and B unchanged, the same Board ID in a new generation rejects the old offer", () => {
  const unchangedA = Object.freeze({ ...fileA, displayName: "export.txt" });
  const unchangedB = Object.freeze({ ...fileB, displayName: "export.txt" });
  const source = unchangedA;
  assert.equal(unchangedA.displayName, unchangedB.displayName);
  assert.notEqual(unchangedA.resourceRef, unchangedB.resourceRef);

  const { authority, stored, commitCalls } = fixture({
    selectedFile: source,
    confirmedSnapshot: { ...selectedSnapshot, source },
    board: { ...offer.board, generationId: "board-2" },
  });
  assert.deepEqual(receiveFilesTextSnapshot(offer, authority), { status: "rejected", reason: "stale-installation" });
  assert.equal(commitCalls(), 0);
  assert.deepEqual(stored, [priorSnapshot]);
});

test("rejects a different Board or an older sender generation", () => {
  assertRejected("stale-installation", { board: { ...offer.board, id: "other-board" } });
  assertRejected("stale-installation", { sender: { ...offer.sender, generationId: "files-2" } });
});

test("revocation, missing approval, and preview permission cannot produce a new snapshot", () => {
  assertRejected("not-authorized", { approval: { ...approved, active: false } });
  assertRejected("not-authorized", { approval: undefined });
  assertRejected("not-authorized", { approval: { ...approved, purpose: "preview" } });
  assertRejected("not-authorized", { approval: { ...approved, requestId: "different-request" } });
});

test("cancellation leaves existing snapshots untouched and returns no success receipt", () => {
  assertRejected("cancelled", { cancelled: true });
});

test("old Board v2 round-trips article and excerpt entries and still rejects a file entry", () => {
  const board: BoardDocument = {
    version: 2,
    entries: [
      { kind: "article", id: "aa".repeat(32) },
      {
        kind: "excerpt", id: "bb".repeat(32),
        snapshot: { title: "old", chapter: "chapter", passage: 1, revision: "cc".repeat(32), text: "old excerpt" },
      },
    ],
  };
  const original = writeBoardDocument(board);
  assert.deepEqual(readBoardDocument(original), board);
  assert.throws(
    () => readBoardDocument(JSON.stringify({ version: 2, entries: [{ kind: "file", id: "aa".repeat(32) }] })),
    /Unknown collection entry type/,
  );
  assert.equal(writeBoardDocument(readBoardDocument(original)), original);
});
