// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import test from "node:test";
import { setImmediate } from "node:timers/promises";
import { createImageShareAdapter } from "../../platforms/web/cavetto-image-sharing.ts";

function deferred<T>() {
  let resolve: (value: T) => void = () => { throw new Error("Promise executor did not run"); };
  const promise = new Promise<T>(accept => { resolve = accept; });
  return { promise, resolve };
}

const png = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aWmQAAAAASUVORK5CYII=", "base64",
);

test("Images keeps B pending when A's successful delivery resolves after reselection", async () => {
  const committedA = deferred<void>();
  const receiptA = deferred<boolean>();
  const consentB = deferred<void>();
  const completed = deferred<void>();
  const recipient = { instance: {}, generation: 7 };
  const confirmations: string[] = [];
  const attempts: string[] = [];
  const received: string[] = [];
  let selected = "a";
  let wakes = 0;
  const adapter = createImageShareAdapter({
    lifetime: new AbortController().signal,
    readSelection: () => ({ id: selected, version: selected, recipient, authorizationGeneration: 4 }),
    async selectImage(id) {
      assert.ok(id);
      selected = id;
    },
    async confirm(offer, signal, { id, gesture }) {
      if (!gesture()) return;
      confirmations.push(id);
      if (id === "b") await consentB.promise;
      signal.throwIfAborted();
      return { offer, version: offer.version, snapshotId: id, mediaType: "image/png",
        image: new Blob([png], { type: "image/png" }) };
    },
    async deliver(_offer, { snapshotId }, claim) {
      attempts.push(snapshotId);
      if (!claim()) return false;
      received.push(snapshotId);
      if (snapshotId === "a") {
        // The append has committed. Delay only its successful return to the sender.
        committedA.resolve();
        return receiptA.promise;
      }
      return true;
    },
    wake() {
      wakes++;
      completed.resolve();
    },
  });

  function dispatch(button: string, action: object) {
    return adapter.dispatch(5, [{ phase: "target", event_type: "click", public_id: button }], action, () => true);
  }
  async function share(id: string) {
    const selection = adapter.projection()?.selection;
    assert.ok(selection);
    assert.equal(selection.id, id);
    const { selectionId, selectionGeneration } = selection;
    assert.equal(await dispatch(`image-share-board-${selectionGeneration}-${selectionId}`,
      { action: "images_share_item", selectionId, selectionGeneration }), "handled");
    const pending = adapter.projection()?.selection;
    assert.ok(pending?.requestId);
    return pending;
  }

  const first = await share("a");
  await committedA.promise;
  assert.deepEqual(received, ["a"]);
  assert.equal(await dispatch("image-next", { action: "images_select", id: "b", selectionGeneration: 1 }), "handled");
  const second = await share("b");
  assert.notEqual(second.requestId, first.requestId);
  assert.deepEqual(confirmations, ["a", "b"]);

  receiptA.resolve(true);
  await setImmediate(); // Drain the sender and adapter promise continuations before granting B.
  assert.deepEqual(adapter.projection(), { selection: second });
  assert.equal(wakes, 0);
  assert.deepEqual(attempts, ["a"]);
  assert.deepEqual(received, ["a"]);

  consentB.resolve();
  await completed.promise;
  await setImmediate(); // Include callbacks queued by the completion notification.
  assert.deepEqual(adapter.projection(), {
    selection: { id: "b", selectionId: second.selectionId, selectionGeneration: 1 }, outcome: "sent",
  });
  assert.equal(wakes, 1);
  assert.deepEqual(confirmations, ["a", "b"]);
  assert.deepEqual(attempts, ["a", "b"]);
  assert.deepEqual(received, ["a", "b"]);
});
