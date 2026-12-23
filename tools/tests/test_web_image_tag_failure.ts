// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { debugBundle } from "../../tests/ts/foundation-bundle.ts";

// Exercise the Web provider through publication, without replacing persistMedia.
const host = readFileSync("platforms/web/cavetto-foundation.js", "utf8");
function section(start: string, end: string) {
  const from = host.indexOf(start);
  const to = host.indexOf(end, from);
  assert.ok(from >= 0 && to > from, start);
  return host.slice(from, to);
}

const key = "images.json";
const selected = "a".repeat(16);
const initial = {
  selected, status: "", receipt: null,
  items: [selected, "b".repeat(16)].map(id => ({
    id, name: "lake.png", path: `images/${id}.png`, meta: "120 bytes",
    favorite: false, hidden: false, tags: [id === selected ? "old" : "neighbor"],
    edits: { rotation: 0, brightness: 0, square: false, mirror: false, monochrome: false },
  })),
};
let stored = JSON.stringify(initial);
let denied = true;
let attempts = 0;
const writes: (typeof initial)[] = [];
const library = {
  async scanHome() { return []; },
  async read(name: string, fallback: unknown) {
    if (name === "images.export.json") return fallback;
    assert.equal(name, key);
    return JSON.parse(stored);
  },
  async compareAndStore(name: string, expected: unknown, value: unknown) {
    assert.equal(name, key);
    assert.equal(JSON.stringify(expected), stored);
    attempts++;
    if (denied) throw new Error("private storage detail");
    stored = JSON.stringify(value);
    writes.push(JSON.parse(stored));
  },
};

// Load the actual pre-attachment declaration. A host without Board sharing still publishes images.
function openProvider() {
  return vm.runInNewContext(`(async () => {
    ${section("function relativeParts(", "// A Files action")}
    ${section("const mediaString =", "export async function bookRenderedContext")}
    ${section("let boardRecipient,", "let boardSharingChanged")}
    ${section("const unavailable = new Set();", "const imageExportPath")}
    ${section("const mediaSnapshots = new Map();", "let books = await loadMedia(")}
    ${section("async function imagePayload(", "function bookPayload(")}
    ${section("async function applyImages(", "function booksVisible(")}
    const dispatch = async request => {
      if (request) images = await updateMedia(indexes.images, images, applyImages, request);
      return imagePayload();
    };
    return { dispatch, snapshots: mediaSnapshots };
  })()`, {
    TextEncoder, crypto: { randomUUID }, structuredClone, library, MEDIA_LIMITS: { [key]: 4096 },
    IMAGE_COUNT: 200, IMAGE_EXT: [], IMAGE_LIMIT: 4096, previewImage: async () => null,
  });
}

const { file, source } = debugBundle("images");
const batches: string[] = [];
let inputNode: number | undefined;
let draft: unknown;
const scene = vm.createContext({
  console, queueMicrotask, setTimeout, clearTimeout,
  cavettoEmit(batch: string) {
    batches.push(batch);
    for (const [op, node, attr, value] of JSON.parse(batch)) {
      if (op !== "attr") continue;
      if (attr === "id" && value === "image-tag-input") inputNode = node;
      if (node === inputNode && attr === "value") draft = value;
    }
  },
});
vm.runInContext(source, scene, { filename: file });
function drain() {
  scene.__cavettoTick();
  return JSON.parse(scene.__cavettoReceive({ type: "drain" }));
}
function publish(value: unknown) {
  batches.length = 0;
  scene.__cavettoReceive({ type: "state", value });
  assert.equal(drain(), null);
}
function click(publicId: string) {
  assert.ok(scene.__cavettoDispatchEvent({ publicId, eventType: "click" }), publicId);
  return drain();
}

const { dispatch, snapshots } = await openProvider();
publish(await dispatch());
assert.equal(click("image-tags"), null);
assert.ok(scene.__cavettoDispatchEvent({
  publicId: "image-tag-input", eventType: "input", inputEpoch: 1, value: "lake",
}));
assert.equal(drain(), null);
const originalInput = inputNode;
assert.ok(originalInput);
assert.equal(draft, "lake");
const request = click("image-tag-add");
assert.deepEqual(request, { action: "images_tag", id: selected, tag: "lake" });
const failed = await dispatch(request);
const notice = "Could not save tags. Your draft is kept. Retry when storage is available.";
assert.equal(failed.status, notice);
assert.equal(failed.receipt, null);
assert.equal(failed.selected, selected);
assert.deepEqual([...failed.items[0].tags], ["old"]);
assert.deepEqual(snapshots.get(key), initial);
assert.equal(stored, JSON.stringify(initial));
assert.equal(attempts, 1);
assert.equal(writes.length, 0);
publish(failed);
assert.equal(inputNode, originalInput);
assert.equal(draft, "lake");
assert.ok(batches.some(batch => batch.includes(notice)));
assert.ok(batches.every(batch => !batch.includes("private storage detail")));

denied = false;
const retry = click("image-tag-add"); // No retyping or reopening the editor.
assert.deepEqual(retry, request);
const retried = await dispatch(retry);
publish(retried);
assert.equal(retried.status, "Image tags updated");
assert.equal(writes.length, 1);
assert.deepEqual(writes[0]?.items[0]?.tags, ["old", "lake"]);
assert.deepEqual([...retried.items[0].tags], ["old", "lake"]);

const fresh = await openProvider();
const reopened = await fresh.dispatch();
assert.equal(reopened.selected, selected);
assert.deepEqual([...reopened.items[0].tags], ["old", "lake"]);
assert.deepEqual([...reopened.items[1].tags], ["neighbor"]);
assert.deepEqual(writes[0]?.items[1], initial.items[1]);

denied = true;
const invalid = await dispatch({ ...request, tag: " " });
assert.equal(invalid.status, "tag must be 1-32 visible UTF-8 bytes");
assert.equal(attempts, 2);
const edit = await dispatch({ action: "images_edit", id: selected, edit: "favorite" });
assert.equal(edit.status, "Could not save changes. Check available storage and try again.");
assert.equal(attempts, 3);
assert.equal(writes.length, 1);
