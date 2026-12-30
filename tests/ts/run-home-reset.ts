// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("home");
const warnings: string[] = [];
const confirmations: number[] = [];
const controls = new Map<string, number>();
const scene = vm.createContext({
  console: { ...console, warn: (...args: unknown[]) => warnings.push(args.join(" ")) },
  queueMicrotask, setTimeout, clearTimeout, performance,
  cavettoEmit(batch: string) {
    for (const [op, node, attr, value] of JSON.parse(batch)) {
      if (op === "attr" && attr === "id") {
        controls.set(value, node);
        if (value === "home-reset-confirm") confirmations.push(node);
      }
    }
  },
});
vm.runInContext(source, scene, { filename: file });

function drain() {
  scene.__cavettoTick();
  const action: unknown = JSON.parse(scene.__cavettoReceive({ type: "drain" }));
  assert.equal(JSON.parse(scene.__cavettoReceive({ type: "drain" })), null);
  return action;
}

const files = { id: 1, provider: "Files", contract: 1, size: "Standard", hidden: false };
const news = { ...files, id: 2, provider: "News" };
const layout = { primary: true, next_id: 3, placements: [files, news] };

function publish(value: Record<string, unknown>) {
  scene.__cavettoReceive({ type: "state", value: structuredClone(value) });
  assert.equal(drain(), null);
}

function press(publicId: string, expected: unknown = null, targetNodeId?: number) {
  const before = confirmations.length;
  scene.__cavettoDispatchEvent({ eventType: "click", publicId, targetNodeId });
  assert.deepEqual(drain(), expected, publicId);
  if (publicId === "home-reset") assert.equal(confirmations.length, before + 1);
}

publish(layout);
press("home-edit");
const heldRemove = controls.get("home-remove");
assert.ok(heldRemove);
publish({ ...layout, placements: [news, files] });
publish(layout);
assert.equal(controls.get("home-remove"), heldRemove);
press("home-next");
press("home-prev");
assert.notEqual(controls.get("home-remove"), heldRemove);
press("home-remove", null, heldRemove);
press("home-resize", { action: "home_edit", edit: "resize", id: 1 });
press("home-reset");
press("home-add-news", { action: "home_add", provider: "news" });
press("home-reset-confirm");

press("home-reset");
press("home-resize", { action: "home_edit", edit: "resize", id: 1 });
press("home-reset-confirm");

press("home-reset");
press("nav-reader", { action: "open_workspace_app", app: "reader" });
publish(layout);
press("home-reset-confirm");

press("home-reset");
press("home-next");
press("home-reset-confirm");

for (const changed of [
  { placements: [news, files] },
  { placements: [files, { ...news, hidden: true }] },
  { placements: [{ ...files, size: "Wide" }, news] },
  { primary: false },
]) {
  press("home-reset");
  publish({ ...layout, ...changed });
  publish(layout);
  press("home-reset-confirm");
}

// A held press must not confirm a replacement prompt. Republishing the same
// layout after the first click must still allow the new confirmation.
const held = confirmations.at(-1);
assert.ok(held);
press("home-reset");
publish({ ...layout, theme: "light", status: "Ready" });
press("home-reset-confirm", null, held);
press("home-reset-confirm", { action: "home_reset" });
press("home-reset-confirm");
const broken = { ...news, id: 5, contract: 2, hidden: true };
const mixed = { ...layout, next_id: 8, placements: [
  files, broken, news, { ...broken, id: 7, contract: 0, hidden: false },
] };
// A held bulk action cannot delete a newly arrived hidden widget,
// even if the first incompatible ID still matches.
publish({ ...mixed, placements: [files, broken] });
const previousGroup = controls.get("home-remove-incompatible");
assert.ok(previousGroup);
scene.__cavettoReceive({ type: "state", value: { ...mixed, placements: [files, broken, news, { ...broken, id: 7 }] } });
press("home-remove-incompatible", null, previousGroup);
assert.notEqual(controls.get("home-remove-incompatible"), previousGroup);
publish({ ...mixed, placements: [files, broken] });
press("home-remove-incompatible", null, previousGroup);
const previousItem = controls.get("home-remove");
assert.ok(previousItem);
publish({ ...mixed, placements: [{ ...files, provider: "News" }, broken, news] });
press("home-remove", null, previousItem);
publish(mixed);
press("home-reset");
press("home-remove-incompatible", { action: "home_edit", edit: "remove_incompatible", id: 5 });
press("home-reset-confirm");
publish(layout);
press("home-remove-incompatible");
const visit = { ...layout, visit: "first" };
publish(visit);
const add = controls.get("home-add-news");
assert.ok(add);
publish({ ...visit, status: "Ready" });
assert.equal(controls.get("home-add-news"), add);
press("home-add-news", { action: "home_add", provider: "news" }, add);
for (const id of ["home-add-news", "home-reset", "home-next", "home-open-1"]) {
  publish(visit);
  const old = controls.get(id);
  assert.ok(old);
  const before = confirmations.length;
  scene.__cavettoReceive({ type: "state", value: { ...visit, visit: "second" } });
  scene.__cavettoDispatchEvent({ eventType: "click", publicId: id, targetNodeId: old });
  assert.equal(drain(), null);
  assert.equal(confirmations.length, before);
  press("home-resize", { action: "home_edit", edit: "resize", id: 1 });
}
press("home-reset");
scene.__cavettoDispatchEvent({ eventType: "click", publicId: "home-reset-confirm" });
press("home-next", { action: "home_reset" });
press("home-resize", { action: "home_edit", edit: "resize", id: 1 });
publish({ ...mixed, storageDenied: true });
press("home-remove-incompatible");
assert.deepEqual(warnings, []);
console.log("HOME_RESET_OK");
