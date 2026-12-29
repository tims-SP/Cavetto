// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("images");
const targets = new Map<string, number>();
const warnings: string[] = [];
const scene = vm.createContext({
  console: { ...console, warn: (...args: unknown[]) => warnings.push(args.join(" ")) },
  queueMicrotask, setTimeout, clearTimeout,
  cavettoEmit(batch: string) {
    for (const [op, node, attr, value] of JSON.parse(batch)) {
      if (op === "attr" && attr === "id") targets.set(value, node);
    }
  },
});
vm.runInContext(source, scene, { filename: file });

function check(expected: unknown = null) {
  scene.__cavettoTick();
  assert.deepEqual(JSON.parse(scene.__cavettoReceive({ type: "drain" })), expected);
}

// Each host publication replaces the entire snapshot, including unchanged tags.
function queue(tags: string[], selected = "a", status = "", listed = ["a", "b"]) {
  const items = listed.map(id => ({
    id, name: id + ".jpg", edits: {}, tags: id === "a" ? [...tags] : [],
  }));
  scene.__cavettoReceive({ type: "state", value: { items, selected, status } });
}

function publish(tags: string[], selected = "a", status = "", listed?: string[]) {
  queue(tags, selected, status, listed);
  check();
}

function click(publicId: string, expected: unknown = null, targetNodeId = targets.get(publicId)) {
  assert.ok(targetNodeId, publicId);
  scene.__cavettoDispatchEvent({ publicId, targetNodeId, eventType: "click" });
  check(expected);
}

let inputEpoch = 0;
function typeTag(value: string) {
  scene.__cavettoDispatchEvent({ publicId: "image-tag-input", eventType: "input", value, inputEpoch: ++inputEpoch });
  check();
}

const add = "image-tag-add";
const save = { action: "images_add_tag", id: "a", tag: "lake" };
publish([]);
click("image-tags");
typeTag(" lake ");
// The confirmation hides the editor, but cancelling it keeps this image's
// draft and must not reactivate the controls that were on screen before.
const retiredAdd = targets.get(add);
click("image-remove");
click(add, null, retiredAdd);
click("image-remove-cancel");
click(add, null, retiredAdd);
click(add, save);
click("image-remove");
click("image-remove-cancel");
click(add); // Suppress duplicate adds before publication.
typeTag("lake");
click(add);
typeTag(" lake ");
click(add);
typeTag("sky");
click(add);
typeTag("lake");
click(add);
publish([], "a", "Could not save tags");
publish([]);
click(add, save); // Explicit retry without typing again.
const before = targets.get("image-tags");
publish(["lake"]);
assert.notEqual(targets.get("image-tags"), before, "confirmation closes the editor");
publish([]);
click("image-tags");
click(add); // Removing the confirmed tag must not revive the old draft.

// Cancelling the draft does not cancel an add that has reached the host.
typeTag("lake");
click(add, save);
click("image-tag-cancel");
click("image-tags");
typeTag(" lake ");
click(add);
publish(["lake"]);
click("image-tags");
click("image-tag-remove-0", { ...save, action: "images_tag" });
click("image-tag-remove-0");
publish([]);

// A quick action and the editor share one pending tag operation for this image.
const picked = { ...save, tag: "picked" };
click("image-tag", picked);
click("image-tag");
typeTag("picked");
click(add);
publish(["picked"]);
click("image-tag-remove-0", { ...picked, action: "images_tag" });
click("image-tag");
publish([]);
click(add, picked); // The quick actions must not discard the manually typed draft.
click("image-tag");
publish(["picked"]);
click("image-tag", { ...picked, action: "images_tag" });
click("image-tag");
publish([]);
click("image-tags");

typeTag("lake");
click(add, save);
typeTag("sky");
click(add);
publish(["lake"]);
click(add, { ...save, tag: "sky" });
publish(["lake"], "a", "Could not save tags");
click("image-tag-cancel");
click("image-tags");
click(add);

typeTag("trees");
click(add, { ...save, tag: "trees" });
const stale = targets.get(add);
click("image-remove");
publish(["lake"], "b");
// A late selection cannot retarget the removal or the editor pinned by a tag edit.
click("image-export", { action: "images_export", id: "a" });
click("image-remove-confirm", { action: "images_remove", id: "a" });
publish([], "b", "", ["b"]);
click("image-tags");
click(add); // B must not inherit A's draft while the controls were hidden.
typeTag("sand");
// The removal prompt wins over a late editor event from the same scene batch.
for (const event of [
  { publicId: "image-tag-input", eventType: "input", value: "late", inputEpoch: ++inputEpoch },
  { publicId: "image-tag-cancel", eventType: "click" },
]) {
  scene.__cavettoDispatchEvent([
    { publicId: "image-remove", eventType: "click", targetNodeId: targets.get("image-remove") },
    { ...event, targetNodeId: targets.get(event.publicId) },
  ]);
  check();
  click("image-remove-cancel");
}
click(add, null, stale);
click(add, { ...save, id: "b", tag: "sand" });
publish(["lake"], "a");
click("image-export", { action: "images_export", id: "b" });
click("image-prev", { action: "images_select", id: "a" });
click("image-tags");
click(add);
for (const update of [queue, publish]) {
  // Removing a pinned image retires its controls even before the next tick.
  publish([], "a", "", ["a"]);
  publish([]);
  const attach = targets.get("image-tag");
  update(["picked"]);
  click("image-tag", null, attach);
  const detach = targets.get("image-tag");
  assert.notEqual(detach, attach);
  update([]);
  click("image-tag", null, detach);
  const forA = targets.get("image-tag");
  update([], "b", "", ["b"]);
  click("image-tag", null, forA);
  const forB = targets.get("image-tag");
  update([], "b", "Library refreshed");
  click("image-tag", { ...picked, id: "b" }, forB);
}
assert.deepEqual(warnings, []);
console.log("IMAGE_TAG_RETRY_OK");
