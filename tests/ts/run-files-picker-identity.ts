// Spec: docs/product/features/FTR-ECO-003-article-save.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("file-manager");
const targets = new Map<string, number>();
const scene = vm.createContext({
  console, queueMicrotask, setTimeout, clearTimeout, performance,
  cavettoEmit(batch: string) {
    for (const [op, node, attr, value] of JSON.parse(batch)) {
      if (op === "attr" && attr === "id") targets.set(value, node);
    }
  },
});
vm.runInContext(source, scene, { filename: file });

function drain() {
  scene.__cavettoTick();
  return JSON.parse(scene.__cavettoReceive({ type: "drain" }));
}

function open() {
  // Files may receive two same-title Save As requests with no empty frame in between.
  scene.__cavettoReceive({ type: "state", value: { picker: "Meadow", files: [] } });
  assert.equal(drain(), null);
}

open();
const held = new Map(targets);
open();
for (const action of ["documents", "archive", "cancel"]) {
  const publicId = "save-" + action;
  const targetNodeId = held.get(publicId);
  assert.ok(targetNodeId);
  scene.__cavettoDispatchEvent({ eventType: "click", publicId, targetNodeId });
  assert.equal(drain(), null, "Old press must not affect a replacement picker: " + action);
  const fresh = targets.get(publicId);
  assert.ok(fresh && fresh !== targetNodeId);
  scene.__cavettoDispatchEvent({ eventType: "click", publicId, targetNodeId: fresh });
  assert.deepEqual(drain(), { action });
  assert.equal(drain(), null);
}
console.log("FILES_PICKER_IDENTITY_OK");
