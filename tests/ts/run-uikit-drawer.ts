// Build a Scene fixture from the showcase entry for the Rune drawer test.
// Run with node --experimental-strip-types tests/ts/run-uikit-drawer.ts.
import assert from "node:assert/strict";
import vm from "node:vm";
import { render } from "../../tools/tests/uikit_scene.mjs";
import { debugBundle } from "./foundation-bundle.ts";

for (const control of ["Sheet", "Drawer"]) {
  const view = render(control, {
    id: "panel", open: true, anchorRef: "opener", name: "Navigation", description: "Pick a page",
  });
  const { attrs } = view.node("panel");
  assert.equal(attrs.modal, true);
  assert.equal(attrs.role, "dialog");
  assert.equal(attrs.anchorRef, "opener");
  assert.equal(attrs.name, "Navigation");
  assert.equal(attrs.description, "Pick a page");
  assert.ok(!attrs["data-drawer-drag"]);
  assert.equal(view.node("panel-handle"), undefined);
}
for (const guard of [{ dismissOnEscape: false }, { dismissOnOutside: false }, { dismissOnDrag: false }]) {
  const view = render("Drawer", { id: "panel", open: true, onOpenChange: assert.fail, ...guard });
  assert.equal(view.node("panel-handle"), undefined);
  assert.equal(view.node("panel").attrs["data-drawer-drag"], false);
}
const requests: boolean[] = [];
const drawer = render("Drawer", {
  id: "panel", open: true, dismissOnOutside: false, dismissOnDrag: true,
  dragLabel: "向左滑动关闭", onOpenChange: (open: boolean) => requests.push(open),
});
assert.equal(drawer.node("panel-handle").attrs.name, "向左滑动关闭");
assert.equal(drawer.node("panel").attrs["data-drawer-drag"], true);
for (const value of [undefined, null, false, "0", NaN, -1, 0.5, 1, 2]) {
  drawer.dispatch("panel-handle", "change", { value });
}
assert.deepEqual(requests, []);
drawer.dispatch("panel-handle", "change", { value: 0 });
assert.deepEqual(requests, [false]);
assert.equal(drawer.node("panel-handle").attrs.value, 1, "Owner has not accepted the request");

// Keep the real mount and every subsequent mutation batch intact. Fixture
// dispatch checks the application response. Rune tests offscreen input separately.
const { file, source } = debugBundle("uikit-showcase");
const batches: unknown[][] = [];
const app = vm.createContext({
  console, performance, queueMicrotask, setTimeout, clearTimeout, TextEncoder,
  cavettoEmit: (payload: string) => batches.push(JSON.parse(payload)),
});
vm.runInContext(source, app, { filename: file });
app.__cavettoTick();
function take() {
  return batches.splice(0);
}
function step(publicId: string, eventType = "click", value?: number) {
  assert.equal(app.__cavettoDispatchEvent({ publicId, eventType, value }), true, publicId);
  app.__cavettoTick();
  return take();
}
const fixture = {
  mount: take(),
  overlays: step("tab-overlays-btn"),
  open: step("showcase-open-drawer-btn"),
  close: step("showcase-drawer", "dismiss"),
};
assert.equal(app.__cavettoDispatchEvent({
  publicId: "showcase-drawer", eventType: "dismiss",
}), false, "Unmounted drawer still responds");
step("showcase-open-drawer-btn");
step("showcase-drawer-handle", "change", 0);
assert.equal(app.__cavettoDispatchEvent({
  publicId: "showcase-drawer-handle", eventType: "change", value: 0,
}), false, "Unmounted handle still responds");
if (process.argv.includes("--fixture")) process.stdout.write(JSON.stringify(fixture));
else console.log("UI_KIT_DRAWER_OK");
