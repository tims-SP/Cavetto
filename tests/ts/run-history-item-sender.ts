// Spec: docs/rfcs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md §5.5 (D12)
import assert from "node:assert/strict";
import { test } from "node:test";
import { createBoardItemIntake } from "../../platforms/web/cavetto-board-item-intake.js";
import { receiveFilesTextSnapshot } from "../../apps/foundation/board-files-share-receiver.ts";
import {
  shareSelectedHistoryItem, type HistoryHandoff, type HistoryShareOffer, type HistoryTextSnapshot,
} from "../../apps/foundation/history-item-sender.ts";

type Context = NonNullable<ReturnType<HistoryHandoff["current"]>>;
type Approval = NonNullable<Awaited<ReturnType<HistoryHandoff["confirm"]>>>;
type Publish = Parameters<HistoryHandoff["commitOnce"]>[1];

const origin = Object.freeze({sourceId: "synthetic-source", itemId: "selected-a", objectVersion: "revision-a",
  capturedAt: 1_700_000_000_000, ownerId: "synthetic-owner", state: "retained"});
const selected = Object.freeze({kind: "history-text", ...origin, selectionId: "choice-a", text: "Alpha 📚"} as const);
const other = Object.freeze({...selected, itemId: "other-b", text: "Bravo 📚"});
const sender = Object.freeze({instanceId: "sender", generation: "sender-1"});
const recipient = Object.freeze({instanceId: "recipient", generation: "board-1"});
const request = {requestId: "request-a", selectionId: selected.selectionId, recipient};

function defer<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(done => { resolve = done; });
  return {promise, resolve};
}

function fixture() {
  const state: { current: Context | undefined } = {current: {sender, recipient, grantGeneration: "grant-1", selected}};
  const cancellation = new AbortController();
  const approvalLifetime = new AbortController();
  const traces: HistoryShareOffer[] = [];
  const rows: HistoryTextSnapshot[] = [];
  const consumed = new Set<string>();
  const handoff: HistoryHandoff = {
    current: () => state.current,
    async confirm(offer) {
      traces.push(offer);
      return {offer, signal: approvalLifetime.signal};
    },
    async commitOnce(approval, publish) {
      const id = approval.offer.requestId;
      if (consumed.has(id)) return false;
      consumed.add(id);
      return publish(row => rows.push(row));
    },
  };
  return {state, traces, rows, handoff, cancellation, approvalLifetime, consumed,
    send: () => shareSelectedHistoryItem(request, handoff, cancellation.signal)};
}

test("one confirmed selection emits one immutable copy with source and no history list", async () => {
  const {send, traces, rows, handoff} = fixture();
  const original = JSON.stringify([selected, other]);
  const commit = handoff.commitOnce;
  handoff.commitOnce = (approved, publish) => commit(approved, append => {
    assert.equal(publish(append), true);
    assert.equal(publish(append), false);
    return true;
  });
  assert.equal(await send(), "delivered");
  assert.deepEqual(traces, [{operation: "share-history-item", requestId: request.requestId, sender, recipient,
    grantGeneration: "grant-1", selection: {...origin, selectionId: selected.selectionId}}]);
  assert.deepEqual(rows, [{kind: "history-text", source: origin, text: selected.text}]);
  assert.ok(Object.isFrozen(rows[0]) && Object.isFrozen(rows[0]?.source));
  assert.equal(await send(), "stale", "a consumed request cannot append twice");
  assert.equal(rows.length, 1);
  assert.equal(JSON.stringify([selected, other]), original);
});

test("decline, cancel while awaiting a decision, and other operation confirmations never publish", async () => {
  const rejected = fixture();
  rejected.handoff.confirm = async () => undefined;
  assert.equal(await rejected.send(), "declined");
  const cancelled = fixture();
  const pending = defer<Approval>();
  const entering = defer<HistoryShareOffer>();
  cancelled.handoff.confirm = offer => { entering.resolve(offer); return pending.promise; };
  const result = cancelled.send();
  const offer = await entering.promise;
  cancelled.cancellation.abort();
  pending.resolve({offer, signal: cancelled.approvalLifetime.signal});
  assert.equal(await result, "stale");
  assert.deepEqual(cancelled.rows, []);

  for (const operation of ["share-text", "share-image"]) {
    const wrong = fixture();
    wrong.handoff.confirm = async offer => ({offer: {...offer, operation}, signal: wrong.approvalLifetime.signal});
    assert.equal(await wrong.send(), "stale");
    assert.deepEqual(wrong.rows, []);
  }
  assert.deepEqual(rejected.rows, []);
});

test("different confirmation bindings and an unavailable selection deliver nothing", async () => {
  const changes: Partial<Approval["offer"]>[] = [
    {requestId: "old-request"}, {grantGeneration: "old-grant"},
    {recipient: {...recipient, generation: "board-2"}},
    {selection: {...selected, objectVersion: "old-version"}},
    {selection: {...selected, ownerId: "other-owner"}},
  ];
  for (const change of changes) {
    const instance = fixture();
    instance.handoff.confirm = async offer => ({offer: {...offer, ...change}, signal: instance.approvalLifetime.signal});
    assert.equal(await instance.send(), "stale");
    assert.deepEqual(instance.rows, []);
  }
  const instance = fixture();
  instance.handoff.current = () => { throw Error("selection unavailable"); };
  assert.equal(await instance.send(), "unavailable");
  assert.deepEqual(instance.rows, []);
});

test("missing provenance or current history access does not request confirmation", async () => {
  for (const invalidate of [
    (context: Context) => ({...context, grantGeneration: ""}),
    (context: Context) => ({...context, selected: {...context.selected, capturedAt: NaN}}),
    (context: Context) => ({...context, selected: {...context.selected, ownerId: ""}}),
    (context: Context) => ({...context, selected: {...context.selected, state: ""}}),
  ]) {
    const instance = fixture();
    assert.ok(instance.state.current);
    instance.state.current = invalidate(instance.state.current);
    assert.equal(await instance.send(), "stale");
    assert.deepEqual(instance.traces, []);
    assert.deepEqual(instance.rows, []);
  }
});

test("an access decision cannot stand in for the selected history source", async () => {
  const decision = Object.freeze({id: "permission-event", payload: Object.freeze({
    capability_id: "clipboard", decision: "allow", permission_state: "granted",
    scope_summary: "system_clipboard_text", reason: "restored",
  })});
  const original = JSON.stringify(selected);
  const instance = fixture();

  assert.equal(await shareSelectedHistoryItem({...request, selectionId: decision.id}, instance.handoff,
    instance.cancellation.signal), "stale");
  assert.deepEqual(instance.traces, [], "a decision identifier must not open content confirmation");

  instance.handoff.confirm = async () => undefined;
  assert.equal(await instance.send(), "declined");

  instance.handoff.confirm = async offer => {
    assert.ok(instance.state.current);
    instance.state.current = {...instance.state.current, recipient: {...recipient, generation: "board-2"}};
    return {offer, signal: instance.approvalLifetime.signal};
  };
  assert.equal(await instance.send(), "stale");
  assert.deepEqual(instance.rows, []);
  assert.equal(JSON.stringify(selected), original);
});

test("Board releases stale confirmation when only the history text changes", async () => {
  const previous = Object.getOwnPropertyDescriptor(globalThis, "document");
  Object.defineProperty(globalThis, "document", {configurable: true, value: {visibilityState: "visible"}});
  try {
    const lifetime = new AbortController();
    const operation = new AbortController();
    let current: Context["selected"] = selected;
    let held = false;
    let appended = 0;
    const intake = createBoardItemIntake({
      recipient: () => ({history: recipient, image: {instance: {}, generation: 1}}),
      async confirm(kind, signal, _gesture, token) {
        assert.equal(held, false);
        held = true;
        current = {...current, text: other.text};
        return {kind, signal, request: token, finish() { held = false; }};
      },
      store: {
        async append(_kind, _id, _data, live, claim) {
          if (!live() || !claim()) return false;
          appended++;
          operation.abort();
          return true;
        },
      },
    });
    const handoff = intake.bindHistory({
      lifetime: lifetime.signal, gesture: () => true,
      current: () => ({sender, selected: current, grantGeneration: "grant-1"}),
    });
    assert.equal(await shareSelectedHistoryItem(request, handoff, operation.signal), "stale");
    assert.equal(held, false, "a skipped commit cannot leave the next confirmation busy");
    assert.equal(appended, 0);
    assert.equal(await shareSelectedHistoryItem({...request, requestId: "request-b"}, handoff, operation.signal),
      "delivered", "a late cancellation cannot undo an acknowledged append");
    assert.equal(appended, 1);
    assert.equal(held, false);
  } finally {
    if (previous) Object.defineProperty(globalThis, "document", previous);
    else Reflect.deleteProperty(globalThis, "document");
  }
});

test("a stale approval releases the host hold without cancelling the caller", async () => {
  const instance = fixture();
  let held = false;
  instance.handoff.confirm = async (offer, signal) => {
    held = true;
    signal.addEventListener("abort", () => { held = false; }, {once: true});
    // Another selection can arrive between the host returning approval and the sender resuming.
    queueMicrotask(() => { instance.state.current = undefined; });
    return {offer, signal};
  };
  assert.equal(await instance.send(), "stale");
  assert.equal(held, false);
  assert.equal(instance.cancellation.signal.aborted, false);
  assert.equal(instance.consumed.size, 0);
  assert.deepEqual(instance.rows, []);
});

test("commit edge rechecks exact text, version, selection, both endpoints, grant and revocation", async () => {
  assert.equal(Buffer.byteLength(selected.text), Buffer.byteLength(other.text));
  const replacements: ((current: Context) => Context | undefined)[] = [
    current => ({...current, selected: {...current.selected, text: other.text}}),
    current => ({...current, selected: {...current.selected, objectVersion: "revision-2"}}),
    current => ({...current, selected: {...current.selected, selectionId: "choice-2"}}),
    current => ({...current, selected: {...current.selected, capturedAt: selected.capturedAt + 1}}),
    current => ({...current, selected: {...current.selected, ownerId: "other-owner"}}),
    current => ({...current, selected: {...current.selected, state: "removed"}}),
    current => ({...current, recipient: {...recipient, instanceId: "another-board"}}),
    current => ({...current, recipient: {...recipient, generation: "board-2"}}),
    current => ({...current, sender: {...sender, generation: "sender-2"}}),
    current => ({...current, grantGeneration: "grant-2"}),
    () => undefined,
  ];
  for (const replace of replacements) {
    const instance = fixture();
    const entered = defer<void>();
    const release = defer<void>();
    const commit = instance.handoff.commitOnce;
    instance.handoff.commitOnce = async (approved, publish) => {
      entered.resolve();
      await release.promise;
      return commit(approved, publish);
    };
    const result = instance.send();
    await entered.promise;
    assert.ok(instance.state.current);
    instance.state.current = replace(instance.state.current);
    release.resolve();
    assert.equal(await result, "stale");
    assert.deepEqual(instance.rows, []);
  }

  const revoked = fixture();
  revoked.handoff.commitOnce = async (_approved, publish) => {
    revoked.approvalLifetime.abort();
    return publish(row => revoked.rows.push(row));
  };
  assert.equal(await revoked.send(), "stale");
  assert.deepEqual(revoked.rows, []);
});

test("publication callbacks delivered after the transaction closes cannot deliver", async () => {
  const instance = fixture();
  const delayed = defer<Publish>();
  instance.handoff.commitOnce = async (_approval, publish) => { delayed.resolve(publish); return false; };
  assert.equal(await instance.send(), "stale");
  const publish = await delayed.promise;
  assert.equal(publish(row => instance.rows.push(row)), false);
  assert.deepEqual(instance.rows, []);
});

test("D07 Files receiver still rejects the separate history snapshot format", async () => {
  const {send, rows} = fixture();
  assert.equal(await send(), "delivered");
  assert.deepEqual(receiveFilesTextSnapshot(rows[0], {transact() { throw Error("unexpected file-text insert"); }}),
    { status: "rejected", reason: "invalid-snapshot" });
});
