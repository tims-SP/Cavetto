// Real Solid component and production Scene event dispatch; no Host layout or pixels.
import assert from "node:assert/strict";
import test from "node:test";
import { render } from "./uikit_scene.mjs";

const mount = props => render("Chart", { id: "chart-test", ...props });
const commands = view => view.node("chart-test").attrs.paintCommands;

test("Chart forwards explicit logical dimensions to its one canvas", () => {
  const view = mount({ width: 120, height: 48, values: [100, 200] });
  const canvas = view.node("chart-test");
  assert.equal(canvas.name, "custom_paint");
  assert.equal(canvas.attrs.width, 120);
  assert.equal(canvas.attrs.height, 48);
  assert.equal(canvas.children.length, 0, "painted bars must not become separate hit targets");
  const zero = mount({ width: 0, height: 0 }).node("chart-test");
  assert.equal(zero.attrs.width, 0);
  assert.equal(zero.attrs.height, 0);
});

test("Chart forwards one click to the canvas callback through production dispatch", () => {
  const events = [];
  const view = mount({ onClick: event => events.push(event), values: [12] });
  assert.equal(view.dispatch("chart-test", "click", { x: 17, y: 29 }), true);
  assert.equal(events.length, 1);
  assert.equal(events[0].type, "click");
  assert.equal(events[0].x, 17);
  assert.equal(events[0].y, 29);
  assert.equal(events[0].target, view.node("chart-test"));
  assert.equal(events[0].currentTarget, view.node("chart-test"));
  assert.equal(view.dispatch("chart-test", "pointerdown"), false);
  assert.equal(events.length, 1, "other events must not synthesize a click");
  assert.equal(view.click("chart-test"), true);
  assert.equal(events.length, 2, "one invocation per click");
  assert.equal(mount({}).click("chart-test"), false);
});

test("Chart leaves defaults and clipping to the existing Host canvas", () => {
  const defaults = mount({ values: [200] }).node("chart-test");
  assert.equal(defaults.attrs.width, undefined);
  assert.equal(defaults.attrs.height, undefined);
  const small = mount({ width: 20, height: 10, values: [200] });
  const bar = commands(small)[0];
  assert.equal(bar.x, 12);
  assert.equal(bar.w, 26);
  assert.equal(bar.y, 8);
  assert.equal(bar.h, 122);
  assert(bar.x + bar.w > 20 && bar.y + bar.h > 10,
    "local commands remain intact for Host clipping, not a second JS crop");
});

test("Chart empty and invalid values do not invent bars or non-finite geometry", () => {
  for (const values of [undefined, null, [], [NaN, Infinity, -Infinity, 0, -1]]) {
    assert.equal(commands(mount({ values })).length, 0);
  }
  const bars = commands(mount({ values: [NaN, -1, 0, Infinity, 100, 200] }));
  assert.equal(bars.length, 2);
  assert.equal(bars[0].x, 164, "invalid slots retain their positions");
  assert.equal(bars[0].h, 61);
  assert.equal(bars[1].h, 122);
  for (const bar of commands(mount({ values: [Number.MIN_VALUE, Number.MAX_VALUE] }))) {
    for (const key of ["x", "y", "w", "h", "radius"]) assert(Number.isFinite(bar[key]), key);
  }
});
