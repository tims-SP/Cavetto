// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import vm from "node:vm";

// Exercise the Web provider through publication, without replacing persistMedia.
const host = readFileSync("platforms/web/cavetto-foundation.js", "utf8");
function section(start: string, end: string) {
  const from = host.indexOf(start);
  const to = host.indexOf(end, from);
  assert.ok(from >= 0 && to > from, start);
  return host.slice(from, to);
}

const key = "images.json";
const initial = {
  selected: "a", status: "", receipt: null,
  items: [{ id: "a", name: "a.png", tags: ["old"], edits: {} }],
};
const snapshots = new Map([[key, structuredClone(initial)]]);
let denied = true;
let attempts = 0;
const writes: (typeof initial)[] = [];
const library = {
  async scanHome() { return []; },
  async store(name: string, value: typeof initial) {
    assert.equal(name, key);
    attempts++;
    if (denied) throw new Error("private storage detail");
    writes.push(structuredClone(value));
  },
};
const dispatch = vm.runInNewContext(`(async request => {
  ${section("async function persistMedia(", "let images = await loadMedia(")}
  ${section("async function imagePayload(", "function bookPayload(")}
  ${section("async function applyImages(", "async function applyBooks(")}
  images = await updateMedia(indexes.images, images, applyImages, request);
  return imagePayload();
})`, {
  TextEncoder, crypto: { randomUUID }, library, images: initial, indexes: { images: key },
  mediaSnapshots: snapshots, unavailable: new Set(), MEDIA_LIMITS: { [key]: 4096 },
  IMAGE_EXT: [], IMAGE_LIMIT: 4096, previewImage: async () => null,
});

const request = { action: "images_tag", id: "a", tag: "lake" };
const failed = await dispatch(request);
assert.equal(failed.status, "Could not save tags. Your draft is kept. Retry when storage is available.");
assert.equal(failed.receipt, null);
assert.equal(failed.selected, "a");
assert.deepEqual([...failed.items[0].tags], ["old"]);
assert.deepEqual(snapshots.get(key), initial);
assert.equal(attempts, 1);
assert.equal(writes.length, 0);

denied = false;
const retried = await dispatch(request);
assert.equal(retried.status, "Image tags updated");
assert.equal(writes.length, 1);
assert.deepEqual(writes[0].items[0].tags, ["old", "lake"]);
assert.deepEqual([...retried.items[0].tags], ["old", "lake"]);

denied = true;
const invalid = await dispatch({ ...request, tag: " " });
assert.equal(invalid.status, "tag must be 1-32 visible UTF-8 bytes");
assert.equal(attempts, 2);
const edit = await dispatch({ action: "images_edit", id: "a", edit: "favorite" });
assert.equal(edit.status, "Could not save changes. Check available storage and try again.");
assert.equal(attempts, 3);
assert.equal(writes.length, 1);
