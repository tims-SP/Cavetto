import assert from "node:assert/strict";
import { test } from "node:test";
import {
  receiveFilesTextSnapshot,
  type FilesTextSnapshot,
  type FilesTextSnapshotStore,
} from "../../apps/foundation/board-files-share-receiver.ts";
import {
  readBoardDocument,
  writeBoardDocument,
  type BoardDocument,
} from "../../apps/foundation/board-document.ts";

interface FixtureFile {
  readonly resourceRef: string;
  readonly objectVersion: string;
  readonly displayName: string;
  readonly text: string;
  readonly privateNote: string;
  readonly path: string;
}

const fileA: FixtureFile = Object.freeze({
  resourceRef: "selected-a", objectVersion: "a-1", displayName: "export.txt",
  text: "confirmed A\r\n📚", privateNote: "local note", path: "private/a",
});
const fileB: FixtureFile = Object.freeze({ ...fileA, resourceRef: "selected-b", objectVersion: "b-1", text: "confirmed B" });
const priorSnapshot: FilesTextSnapshot = { kind: "file-text", snapshotId: "prior", text: "retained snapshot" };
const approval = {
  requestId: "request-a", snapshotId: "host-snapshot-a", operation: "share-text",
  senderId: "local-files", boardId: "known-board", boardGeneration: "board-1", grantGeneration: "grant-1",
  resourceRef: fileA.resourceRef, objectVersion: fileA.objectVersion,
};

interface HostState {
  requestId: string;
  senderId: string;
  boardId: string;
  boardGeneration: string;
  grantGeneration: string;
  selection: FixtureFile;
  confirmedFile: FixtureFile;
  cancelled: boolean;
  revoked: boolean;
  confirmation: "share-text" | "preview";
}

function receiver() {
  const stored = new Map([[priorSnapshot.snapshotId, priorSnapshot]]);
  const store: FilesTextSnapshotStore = {
    transact(snapshotId, receive) {
      return receive(stored.get(snapshotId), (snapshot) => {
        assert.equal(stored.has(snapshotId), false);
        stored.set(snapshotId, snapshot);
      });
    },
  };
  return { stored, store };
}

/** Models the Host commit check for this isolated receiver test. */
function deliverFromHostFixture(overrides: Partial<HostState> = {}) {
  const { stored, store } = receiver();
  const state: HostState = {
    requestId: approval.requestId, senderId: approval.senderId, boardId: approval.boardId,
    boardGeneration: approval.boardGeneration, grantGeneration: approval.grantGeneration,
    selection: fileA, confirmedFile: fileA, cancelled: false, revoked: false, confirmation: "share-text",
    ...overrides,
  };
  if (state.cancelled || state.revoked || state.confirmation !== approval.operation ||
      state.requestId !== approval.requestId || state.senderId !== approval.senderId ||
      state.boardId !== approval.boardId || state.boardGeneration !== approval.boardGeneration ||
      state.grantGeneration !== approval.grantGeneration ||
      state.selection.resourceRef !== approval.resourceRef || state.selection.objectVersion !== approval.objectVersion ||
      state.confirmedFile.resourceRef !== approval.resourceRef ||
      state.confirmedFile.objectVersion !== approval.objectVersion) {
    return { stored, delivery: undefined, receipt: undefined };
  }
  const delivery: FilesTextSnapshot = {
    kind: "file-text", snapshotId: approval.snapshotId, text: state.confirmedFile.text,
  };
  return { stored, delivery, receipt: receiveFilesTextSnapshot(delivery, store) };
}

function assertNoDelivery(result: ReturnType<typeof deliverFromHostFixture>) {
  assert.equal(result.delivery, undefined);
  assert.equal(result.receipt, undefined);
  assert.deepEqual([...result.stored.values()], [priorSnapshot]);
}

test("A and B with the same title only consume the snapshot bound to selected A", () => {
  assert.equal(fileA.displayName, fileB.displayName);
  const result = deliverFromHostFixture();
  const expected = { kind: "file-text", snapshotId: approval.snapshotId, text: fileA.text };
  assert.deepEqual(result.delivery, expected);
  assert.deepEqual(result.receipt, { status: "received", snapshotId: approval.snapshotId });
  assert.deepEqual([...result.stored.values()], [priorSnapshot, expected]);
  assertNoDelivery(deliverFromHostFixture({ selection: fileB }));
  assertNoDelivery(deliverFromHostFixture({ confirmedFile: fileB }));
});

test("the same Board ID in a new generation rejects the old confirmation while A and B are unchanged", () => {
  assertNoDelivery(deliverFromHostFixture({ boardGeneration: "board-2" }));
  const result = deliverFromHostFixture();
  assert.equal(result.delivery?.text, fileA.text);
  assert.equal(fileB.objectVersion, "b-1");
});

test("a different request, sender, object version, recipient, or grant generation does not deliver", () => {
  const revisedA = { ...fileA, objectVersion: "a-2" };
  assertNoDelivery(deliverFromHostFixture({ selection: revisedA, confirmedFile: revisedA }));
  assertNoDelivery(deliverFromHostFixture({ requestId: "request-b" }));
  assertNoDelivery(deliverFromHostFixture({ senderId: "other-files" }));
  assertNoDelivery(deliverFromHostFixture({ boardId: "other-board" }));
  assertNoDelivery(deliverFromHostFixture({ grantGeneration: "grant-2" }));
});

test("cancel, revocation, and preview-only authorization leave prior snapshots intact", () => {
  assertNoDelivery(deliverFromHostFixture({ cancelled: true }));
  assertNoDelivery(deliverFromHostFixture({ revoked: true }));
  assertNoDelivery(deliverFromHostFixture({ confirmation: "preview" }));
});

test("the receiver is idempotent and rejects a reused snapshot ID with different text", () => {
  const { stored, store } = receiver();
  const snapshot = { kind: "file-text", snapshotId: approval.snapshotId, text: fileA.text } as const;
  const receipt = receiveFilesTextSnapshot(snapshot, store);
  assert.deepEqual(receipt, { status: "received", snapshotId: snapshot.snapshotId });
  assert.deepEqual(receiveFilesTextSnapshot({ ...snapshot }, store), receipt);
  assert.deepEqual(receiveFilesTextSnapshot({ ...snapshot, text: fileB.text }, store), {
    status: "rejected", reason: "snapshot-conflict",
  });
  assert.deepEqual([...stored.values()], [priorSnapshot, snapshot]);
});

test("equal text from separate confirmations stays distinct when an earlier delivery repeats", () => {
  const { stored, store } = receiver();
  const first: FilesTextSnapshot = { kind: "file-text", snapshotId: approval.snapshotId, text: fileA.text };
  const second = { ...first, snapshotId: "host-snapshot-b" };
  const expected = new Map([priorSnapshot, first, second].map(snapshot => [snapshot.snapshotId, { ...snapshot }]));
  // The sender can reuse its message object after delivery. Board owns the confirmed values.
  const delivery = { ...first };
  assert.deepEqual(receiveFilesTextSnapshot(delivery, store), { status: "received", snapshotId: first.snapshotId });
  delivery.snapshotId = second.snapshotId;
  assert.deepEqual(receiveFilesTextSnapshot(delivery, store), { status: "received", snapshotId: second.snapshotId });
  delivery.text = fileB.text;
  assert.deepEqual(receiveFilesTextSnapshot(first, store), { status: "received", snapshotId: first.snapshotId });
  assert.deepEqual(stored, expected);
});

test("the receiver rejects extra fields, preview tickets, and incomplete snapshots", () => {
  const { stored, store } = receiver();
  const snapshot = { kind: "file-text", snapshotId: approval.snapshotId, text: fileA.text };
  for (const delivery of [
    { ...snapshot, path: fileA.path },
    { ...snapshot, privateNote: fileA.privateNote },
    { ...snapshot, previewTicket: "preview" },
    { kind: "file-text", snapshotId: approval.snapshotId },
  ]) {
    assert.deepEqual(receiveFilesTextSnapshot(delivery, store), { status: "rejected", reason: "invalid-snapshot" });
  }
  assert.deepEqual([...stored.values()], [priorSnapshot]);
});

test("old Board v2 round-trips article and excerpt entries and still rejects a file snapshot", () => {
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
    () => readBoardDocument(JSON.stringify({ version: 2, entries: [{ ...priorSnapshot, id: "aa".repeat(32) }] })),
    /Unknown collection entry type/,
  );
  assert.equal(writeBoardDocument(readBoardDocument(original)), original);
});
