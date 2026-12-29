import assert from "node:assert/strict";
import test from "node:test";
import { crc32, deflateSync } from "node:zlib";
import { createImageItemSender } from "../../apps/foundation/image-item-sender.ts";

function pixel(channel) {
  function chunk(name, bytes) {
    const payload = Buffer.concat([Buffer.from(name), bytes]);
    const size = Buffer.alloc(4);
    const crc = Buffer.alloc(4);
    size.writeUInt32BE(bytes.length);
    crc.writeUInt32BE(crc32(payload));
    return Buffer.concat([size, payload, crc]);
  }
  const header = Buffer.from([0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", header),
    chunk("IDAT", deflateSync(Buffer.from([0, channel, 0, 0]))), chunk("IEND", Buffer.alloc(0)),
  ]);
}

const a = pixel(31);
const b = pixel(63);
assert.equal(a.length, b.length);
assert.notDeepEqual(a, b);
const imageA = { selectionId: "a", version: "a-v1" };
const imageB = { selectionId: "b", version: "b-v1" };

function fixture() {
  const offers = [];
  const deliveries = [];
  const owner = new AbortController();
  const receiver = { instance: {}, generation: 7 };
  const versions = new Map([["a", "a-v1"], ["b", "b-v1"]]);
  const state = { receiver, versions, authorizationGeneration: 4, beforeCommit: async () => {} };
  const sender = createImageItemSender({
    lifetime: owner.signal,
    readBinding(id) {
      const version = versions.get(id);
      return version && { version, recipient: state.receiver, authorizationGeneration: state.authorizationGeneration };
    },
    confirm(offer, signal) {
      return new Promise(resolve => offers.push({ offer, signal, resolve }));
    },
    async deliver(offer, item, claim) {
      await state.beforeCommit();
      if (!claim()) return false;
      assert.equal(claim(), false, "an accepted offer cannot be claimed twice");
      deliveries.push({ offer, item });
      return true;
    },
  });
  function approve(index, bytes = a, snapshotId = "image-once") {
    const { offer, resolve } = offers[index];
    resolve({ offer, version: offer.version, snapshotId, mediaType: "image/png", image: new File([bytes], "must-not-travel.png", {
      type: "image/png",
    }) });
  }
  sender.select(imageA);
  return { sender, offers, deliveries, state, owner, approve };
}

test("L25: selecting A again retires the old confirmation even with unchanged version and receiver", async () => {
  const { sender, offers, deliveries, approve } = fixture();
  const stale = sender.send();
  sender.select(imageB);
  sender.select(imageA);
  assert.equal(offers[0].signal.aborted, true);
  const fresh = sender.send();
  assert.equal(offers[0].offer.version, offers[1].offer.version);
  assert.equal(offers[0].offer.recipient.instance, offers[1].offer.recipient.instance);
  assert.equal(offers[0].offer.recipient.generation, offers[1].offer.recipient.generation);
  assert.notEqual(offers[0].offer.selectionGeneration, offers[1].offer.selectionGeneration);
  approve(0);
  assert.equal(await stale, "stale");
  assert.deepEqual(deliveries, []);
  approve(1);
  assert.equal(await fresh, "sent");
  assert.equal(deliveries.length, 1);
  assert.deepEqual(Object.keys(deliveries[0].item).sort(), ["image", "kind", "mediaType", "snapshotId"]);
  const item = deliveries[0].item;
  assert.equal(item.image.type, "image/png");
  assert.equal("name" in item.image, false);
  assert.deepEqual(Buffer.from(await item.image.arrayBuffer()), a);
});

test("cancellation, equal-length replacement, old receiver or authorization, and retirement deliver nothing", async () => {
  const changes = [
    [({ sender }) => sender.cancel(), "cancelled"],
    [({ state }) => state.versions.set("a", "a-v2"), "stale"],
    [({ state }) => { state.receiver = { ...state.receiver, instance: {} }; }, "stale"],
    [({ state }) => { state.receiver = { ...state.receiver, generation: 8 }; }, "stale"],
    [({ state }) => { state.authorizationGeneration++; }, "stale"],
    [({ owner }) => owner.abort(), "stale"],
  ];
  for (const [change, expected] of changes) {
    const f = fixture();
    const pending = f.sender.send();
    change(f);
    f.approve(0, b);
    assert.equal(await pending, expected);
    assert.deepEqual(f.deliveries, []);
  }
  const changedSnapshot = fixture();
  const changed = changedSnapshot.sender.send();
  const { offer, resolve } = changedSnapshot.offers[0];
  resolve({ offer, version: "a-v2", snapshotId: "wrong-version", mediaType: "image/png",
    image: new Blob([b], {type: "image/png"}) });
  assert.equal(await changed, "stale");
  assert.deepEqual(changedSnapshot.deliveries, []);

  const f = fixture();
  const pending = f.sender.send();
  f.offers[0].resolve(undefined);
  assert.equal(await pending, "cancelled");
  assert.deepEqual(f.deliveries, []);
});

test("an in-flight commit rechecks the original offer and a snapshot ID cannot be sent again", async () => {
  const f = fixture();
  f.state.beforeCommit = async () => { f.state.versions.set("a", "a-v2"); };
  const expired = f.sender.send();
  f.approve(0);
  assert.equal(await expired, "stale");
  assert.deepEqual(f.deliveries, []);

  f.state.beforeCommit = async () => {};
  f.state.versions.set("a", "a-v1");
  f.sender.select(imageA);
  const fresh = f.sender.send();
  f.approve(1, a, "fresh-image");
  assert.equal(await fresh, "sent");
  const replay = f.sender.send();
  f.approve(2, a, "fresh-image");
  assert.equal(await replay, "duplicate");
  assert.equal(f.deliveries.length, 1);
});

test("a different offer or plain text posing as PNG never reaches delivery", async () => {
  const f = fixture();
  for (const [i, image] of [new Blob(["text".repeat(16)], {type: "image/png"}),
    new Blob([a], {type: "text/plain"}), new Blob([a], {type: "image/png"}),
    new Blob([a], {type: "image/png"})].entries()) {
    const pending = f.sender.send();
    const { offer, resolve } = f.offers[i];
    resolve({ offer: i === 2 ? { ...offer } : offer, version: offer.version,
      snapshotId: i === 3 ? "Imports/private.png" : "invalid", mediaType: "image/png", image });
    assert.equal(await pending, "invalid-snapshot");
  }
  assert.deepEqual(f.deliveries, []);
});
