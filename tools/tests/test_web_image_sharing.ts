// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import test from "node:test";
import { createImageShareAdapter } from "../../platforms/web/cavetto-image-sharing.ts";

type Host = Parameters<typeof createImageShareAdapter>[0];
type Offer = Parameters<Host["confirm"]>[0];
type Delivery = Parameters<Host["deliver"]>[1];
type Confirmation = Awaited<ReturnType<Host["confirm"]>>;
type Source = NonNullable<ReturnType<Host["readSelection"]>>;

const png = Uint8Array.from(Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aWmQAAAAASUVORK5CYII=", "base64",
));

function deferred<T>() {
  let resolve: (value: T) => void = () => { throw Error("Promise executor did not run"); };
  const promise = new Promise<T>(accept => { resolve = accept; });
  return { promise, resolve };
}

function fixture(receipt?: Promise<boolean>) {
  const owner = new AbortController();
  const initial: Source = { id: "image-a", version: "image-a-v1",
    recipient: { instance: {}, generation: 7 }, authorizationGeneration: 4 };
  const state = { source: initial as Source | undefined, choices: [] as Array<string | null>,
    beforeSelect: Promise.resolve(), beforeCommit: Promise.resolve() };
  const confirmations: Array<{ offer: Offer; signal: AbortSignal; id: string; resolve: (value: Confirmation) => void }> = [];
  const deliveries: Delivery[] = [];
  const duplicateClaims: boolean[] = [];
  const completed = deferred<void>();
  const committing = deferred<void>();
  const claimed = deferred<void>();
  const adapter = createImageShareAdapter({
    lifetime: owner.signal,
    readSelection: () => state.source,
    async selectImage(id) {
      state.choices.push(id);
      await state.beforeSelect;
      state.source = id === null ? undefined : { ...initial, id, version: id + "-v1" };
    },
    confirm(offer, signal, input) {
      if (!input.gesture()) return Promise.resolve(undefined);
      const result = deferred<Confirmation>();
      confirmations.push({ offer, signal, id: input.id, resolve: result.resolve });
      return result.promise;
    },
    async deliver(_offer, image, claim) {
      committing.resolve();
      await state.beforeCommit;
      if (!claim()) return false;
      deliveries.push(image);
      duplicateClaims.push(claim());
      claimed.resolve();
      return receipt ?? true;
    },
    wake: completed.resolve,
  });
  function approve(index: number, snapshotId = "image-once") {
    const confirmation = confirmations[index];
    assert.ok(confirmation);
    const { offer, resolve } = confirmation;
    resolve({ offer, version: offer.version, snapshotId, mediaType: "image/png",
      image: new File([png], "private.png", { type: "image/png" }) });
  }
  function selection() {
    const current = adapter.projection()?.selection;
    assert.ok(current);
    return current;
  }
  return { adapter, selection, state, initial, owner, confirmations, deliveries, duplicateClaims, completed,
    committing, claimed, approve };
}

const click = (public_id: string) => ({ public_id, phase: "target", event_type: "click", origin_node_id: null });
const trusted = () => true;

function share(selection: ReturnType<ReturnType<typeof fixture>["selection"]>) {
  const { selectionId, selectionGeneration } = selection;
  const key = selectionGeneration + "-" + selectionId;
  return { button: "image-share-board-" + key,
    action: { action: "images_share_item", selectionId, selectionGeneration } };
}

test("only the direct Images share action opens one confirmation for the selected source", async () => {
  const { adapter, selection, initial, confirmations, approve, deliveries, duplicateClaims, completed } = fixture();
  const current = selection();
  const { action, button } = share(current);
  assert.deepEqual(Object.keys(current).sort(), ["id", "selectionGeneration", "selectionId"]);
  assert.equal(current.id, initial.id);
  assert.equal(current.selectionGeneration, 0);
  for (const [owner, events] of [
    [3, [click(button)]],
    [5, [click("image-export")]],
    [5, [{ ...click(button), phase: "bubble" }]],
    [5, [{ ...click(button), origin_node_id: 8 }]],
    [5, [{ ...click(button), event_type: "input" }]],
    [5, [click(button), click(button)]],
  ] as const) {
    assert.equal(await adapter.dispatch(owner, events, action, trusted), "rejected");
  }
  assert.equal(await adapter.dispatch(5, [click(button)], action), "rejected");
  assert.equal(await adapter.dispatch(5, [click(button)], { ...action, path: "Imports/private.png" }, trusted), "rejected");
  assert.equal(confirmations.length, 0);
  assert.equal(await adapter.dispatch(5, [click(button)], action, trusted), "handled");
  assert.equal(await adapter.dispatch(5, [click(button)], action, trusted), "rejected");
  assert.ok(selection().requestId);
  assert.equal(confirmations.length, 1);
  assert.equal(confirmations[0]?.id, initial.id);
  assert.equal(confirmations[0]?.offer.recipient.instance, initial.recipient.instance);
  approve(0);
  await completed.promise;
  assert.equal(selection().requestId, undefined);
  assert.equal(adapter.projection()?.outcome, "sent");
  assert.equal(deliveries.length, 1);
  assert.deepEqual(duplicateClaims, [false]);
  const item = deliveries[0];
  assert.ok(item);
  assert.deepEqual(Object.keys(item).sort(), ["image", "kind", "mediaType", "snapshotId"]);
  assert.equal(item.mediaType, "image/png");
  assert.deepEqual(new Uint8Array(await item.image.arrayBuffer()), png);
});

test("an expired input gesture produces no confirmation or delivery", async () => {
  const { adapter, selection, confirmations, deliveries, completed } = fixture();
  const { action, button } = share(selection());
  assert.equal(await adapter.dispatch(5, [click(button)], action, () => false), "handled");
  await completed.promise;
  assert.equal(selection().requestId, undefined);
  assert.equal(adapter.projection()?.outcome, "cancelled");
  assert.deepEqual(confirmations, []);
  assert.deepEqual(deliveries, []);
});

test("cancelling after Board claims the image leaves the outcome to the storage receipt", async () => {
  for (const saved of [true, false]) {
    const receipt = deferred<boolean>();
    const { adapter, selection, approve, deliveries, claimed, completed } = fixture(receipt.promise);
    const { action, button } = share(selection());
    assert.equal(await adapter.dispatch(5, [click(button)], action, trusted), "handled");
    const { requestId } = selection();
    assert.ok(requestId);
    approve(0);
    await claimed.promise;
    const cancel = { ...action, action: "images_cancel_share", requestId };
    const key = button.replace("image-share-board-", "image-share-board-cancel-") + "-" + requestId;
    assert.equal(await adapter.dispatch(5, [click(key)], cancel), "handled");
    assert.equal(adapter.projection()?.outcome, undefined);
    assert.equal(selection().requestId, requestId);
    assert.equal(await adapter.dispatch(5, [click(button)], action, trusted), "rejected");
    receipt.resolve(saved);
    await completed.promise;
    assert.equal(adapter.projection()?.outcome, saved ? "sent" : "unconfirmed");
    assert.equal(selection().requestId, undefined);
    assert.equal(deliveries.length, 1);
    assert.equal(await adapter.dispatch(5, [click(key)], cancel), "rejected");
  }
});

test("cancellation binds to the currently projected request and late consent delivers nothing", async () => {
  const { adapter, selection, confirmations, approve, deliveries, completed } = fixture();
  const { action, button } = share(selection());
  assert.equal(await adapter.dispatch(5, [click(button)], action, trusted), "handled");
  const { requestId } = selection();
  assert.ok(requestId);
  const cancelButton = button.replace("image-share-board-", "image-share-board-cancel-") + "-" + requestId;
  const cancel = { ...action, action: "images_cancel_share", requestId };
  assert.equal(await adapter.dispatch(5, [click(cancelButton)], cancel), "handled");
  assert.equal(confirmations[0]?.signal.aborted, true);
  assert.equal(adapter.projection()?.outcome, "cancelled");
  assert.equal(await adapter.dispatch(5, [click(button)], action, trusted), "handled");
  assert.equal(adapter.projection()?.outcome, undefined);
  assert.notEqual(selection().requestId, requestId);
  assert.equal(await adapter.dispatch(5, [click(cancelButton)], cancel), "rejected");
  approve(0, "cancelled");
  assert.equal(deliveries.length, 0);
  approve(1, "current");
  await completed.promise;
  assert.deepEqual(deliveries.map(item => item.snapshotId), ["current"]);
  assert.equal(adapter.projection()?.outcome, "sent");
});

test("a public reselection retires the old binding before awaiting the legacy host update", async () => {
  const { adapter, selection, confirmations, approve, deliveries, state } = fixture();
  const before = selection();
  const old = share(before);
  assert.equal(await adapter.dispatch(5, [click(old.button)], old.action, trusted), "handled");
  const apply = deferred<void>();
  state.beforeSelect = apply.promise;
  const request = { action: "images_select", id: before.id, selectionGeneration: 1 };
  assert.equal(await adapter.dispatch(5, [click("image-export")], request), "rejected");
  assert.deepEqual(state.choices, []);
  const moving = adapter.dispatch(5, [click("image-select")], request);
  assert.deepEqual(adapter.projection(), {});
  assert.equal(confirmations[0]?.signal.aborted, true);
  approve(0);
  apply.resolve();
  assert.equal(await moving, "handled");
  assert.deepEqual(state.choices, [before.id]);
  assert.deepEqual(deliveries, []);
  const after = selection();
  assert.equal(after.id, before.id);
  assert.equal(after.selectionGeneration, 1);
  assert.notEqual(after.selectionId, before.selectionId);
  assert.equal(await adapter.dispatch(5, [click(old.button)], old.action, trusted), "rejected");
  assert.equal(await adapter.dispatch(5, [click("image-select")], request), "rejected");
  assert.equal(await adapter.dispatch(5, [click("image-select")], { action: "images_select", id: before.id }), "legacy");
  assert.deepEqual(state.choices, [before.id]);
  assert.equal(await adapter.dispatch(5, [click("image-hidden-library")],
    { action: "images_select", id: null, selectionGeneration: 2 }), "handled");
  assert.deepEqual(state.choices, [before.id, null]);
  assert.deepEqual(adapter.projection(), {});
});

const changedSources: Record<string, (source: Source) => Source | undefined> = {
  "source version": source => ({ ...source, version: "new-version" }),
  "authorization generation": source => ({ ...source, authorizationGeneration: 5 }),
  "recipient instance": source => ({ ...source, recipient: { ...source.recipient, instance: {} } }),
  "recipient generation": source => ({ ...source, recipient: { ...source.recipient, generation: 8 } }),
  "loss of access": () => undefined,
};
for (const [change, next] of Object.entries(changedSources)) {
  test("a change in " + change + " rejects the outstanding commit even before a new projection", async () => {
    const { adapter, selection, initial, state, approve, deliveries, committing, completed } = fixture();
    const write = deferred<void>();
    state.beforeCommit = write.promise;
    const { action, button } = share(selection());
    assert.equal(await adapter.dispatch(5, [click(button)], action, trusted), "handled");
    approve(0);
    await committing.promise;
    state.source = next(initial);
    write.resolve();
    await completed.promise;
    assert.deepEqual(deliveries, []);
    assert.equal(adapter.projection()?.outcome, undefined);
    assert.equal(await adapter.dispatch(5, [click(button)], action, trusted), "rejected");
  });
}

test("lifetime retirement clears the projection and the outstanding confirmation", async () => {
  const { adapter, selection, owner, confirmations, approve, deliveries } = fixture();
  const { action, button } = share(selection());
  assert.equal(await adapter.dispatch(5, [click(button)], action, trusted), "handled");
  owner.abort();
  assert.equal(adapter.projection(), undefined);
  assert.equal(confirmations[0]?.signal.aborted, true);
  approve(0);
  assert.equal(await adapter.dispatch(5, [click(button)], action, trusted), "rejected");
  assert.deepEqual(deliveries, []);
});
