// Spec: docs/product/features/FTR-ECO-003-article-save.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("file-manager");
const scopes = new Set<number>();
const targets = new Map<string, number>();
const scene = vm.createContext({
  console, queueMicrotask, setTimeout, clearTimeout, performance,
  cavettoEmit(batch: string) {
    for (const [op, node, attr, value] of JSON.parse(batch)) {
      assert.ok(!(op === "create" && value === "overlay_scope"), "Keep the adjacent Board interactive");
      if (op === "attr" && attr === "focusScope" && value === true) scopes.add(node);
      if (op === "attr" && attr === "id") targets.set(value, node);
    }
  },
});
vm.runInContext(source, scene, { filename: file });

function drain() {
  scene.__cavettoTick();
  return JSON.parse(scene.__cavettoReceive({ type: "drain" }));
}

const picker = "save-picker";
const offer = { id: "destination", label: "Garden" };
function replace(remoteOffer?: typeof offer) {
  // Equal display titles do not imply equal requests.
  scene.__cavettoReceive({ type: "state", value: { picker: "Meadow", files: [], remoteOffer } });
}
function open(remoteOffer?: typeof offer) {
  replace(remoteOffer);
  assert.equal(drain(), null);
  const id = targets.get(picker);
  assert.ok(id && scopes.has(id));
}
function send(publicId: string, frame = targets) {
  const targetNodeId = frame.get(publicId);
  assert.ok(targetNodeId, publicId);
  scene.__cavettoDispatchEvent({ eventType: publicId === picker ? "dismiss" : "click", publicId, targetNodeId });
}

const choices = ["save-documents", "save-archive", "save-cancel", picker];
for (const remote of [undefined, offer]) {
  for (const first of choices) {
    open(remote);
    const held = new Map(targets);
    replace(remote);
    send(first, held); // Replacement queued before Solid retires the old node.
    assert.equal(drain(), null);
    for (const id of choices) {
      assert.notEqual(held.get(id), targets.get(id));
      send(id, held);
      assert.equal(drain(), null, "Retired picker: " + id);
    }
    send(first);
    for (const id of choices) send(id);
    assert.deepEqual(drain(), { action: first === picker ? "cancel" : first.slice(5) });
    for (const id of choices) send(id);
    assert.equal(drain(), null, "Each request can finish only once");
  }
}

const confirm = "save-remote-confirm";
for (const first of [picker, "save-cancel", confirm]) {
  open(offer);
  send("save-remote");
  assert.equal(drain(), null);
  const review = new Map(targets);
  send(first);
  send(first === confirm ? picker : confirm);
  assert.deepEqual(drain(), first === confirm ? { action: "save_remote", id: offer.id } : { action: "cancel" });
  open(offer);
  send("save-remote");
  assert.equal(drain(), null);
  for (const id of [picker, "save-cancel", confirm]) send(id, review);
  assert.equal(drain(), null);
  send(picker);
  assert.deepEqual(drain(), { action: "cancel" });
}
console.log("FILES_PICKER_IDENTITY_OK");
