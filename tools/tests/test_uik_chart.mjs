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

test("Chart flushes a pending canvas change before the next click in a host batch", () => {
  for (const change of ["clear", "rename", "replace", "retain"]) {
    const clicks = [];
    const view = mount({
      values: [12, 24],
      onClick(event) {
        clicks.push(["original", event.sequence]);
        if (change === "clear") view.queueUpdate({ onClick: undefined });
        if (change === "rename") view.queueUpdate({ id: "renamed" });
        if (change === "replace") view.queueUpdate({ onClick: next => clicks.push(["new", next.sequence]) });
      },
    });
    const target = { eventType: "click", publicId: "chart-test", targetNodeId: view.node("chart-test").id };
    view.dispatchEvents([{ ...target, sequence: 1 }, { ...target, sequence: 2 }]);
    const expected = [["original", 1]];
    if (change === "replace") expected.push(["new", 2]);
    if (change === "retain") expected.push(["original", 2]);
    assert.deepEqual(clicks, expected, change);
  }
});

test("Chart rejects a queued point press when a canvas click retires its slot", () => {
  for (const values of [[], [12], [12, NaN]]) {
    const view = mount({ values: [12, 24], onClick: () => view.queueUpdate({ values }) });
    const point = "chart-test-point-2";
    const retired = view.node(point).id;
    view.dispatchEvents([
      { eventType: "click", publicId: "chart-test", targetNodeId: view.node("chart-test").id },
      { eventType: "click", publicId: point, targetNodeId: retired },
    ]);
    assert.equal(view.node(point), undefined);
    assert.equal(view.node("chart-test-selection"), undefined);
    view.update({ values: [0, 42] });
    assert.equal(view.node(point).attrs.checked, false);
    assert.equal(view.dispatch(point, "click", { targetNodeId: retired }), false);
    view.click(point);
    assert.equal(view.node("chart-test-selection").attrs.name, "Point 2: 42");
  }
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
  const extreme = mount({ values: [Number.MIN_VALUE, Number.MAX_VALUE] });
  const [small, large] = commands(extreme);
  assert.equal(Math.fround(small.h), 1);
  assert.equal(Math.fround(small.y), 129);
  assert.equal(Math.fround(large.h), 122);
  assert.equal(extreme.node("chart-test-point-1").attrs.name, "Point 1: 5e-324");
  for (const bar of commands(extreme)) {
    for (const key of ["x", "y", "w", "h", "radius"]) assert(Number.isFinite(bar[key]), key);
  }
});

test("Chart exposes only painted data slots as focusable, named choices", () => {
  const view = mount({ name: "Daily pages", values: [0, 12, NaN, 24, Infinity] });
  const group = view.node("chart-test-points");
  assert.equal(group.attrs.role, "radiogroup");
  assert.equal(group.attrs.name, "Daily pages");
  assert.deepEqual(Array.from(group.children, child => child.attrs.id),
    ["chart-test-point-2", "chart-test-point-4"]);
  for (const [slot, value] of [[2, 12], [4, 24]]) {
    const point = view.node(`chart-test-point-${slot}`);
    assert.equal(point.attrs.role, "radio");
    assert.equal(point.attrs.focusable, true);
    assert.equal(point.attrs.checked, false);
    assert.equal(point.attrs.name, `Point ${slot}: ${value}`);
  }
  assert.equal(mount({ values: [0, NaN] }).node("chart-test-points"), undefined);
});

test("Chart point activation updates the readable selection and preserves canvas clicks", () => {
  const events = [];
  const view = mount({ values: [12, 24], onClick: event => events.push(event) });
  const canvas = view.node("chart-test");
  const paint = canvas.attrs.paintCommands;
  const first = view.node("chart-test-point-1");
  const second = view.node("chart-test-point-2");

  assert.equal(view.node("chart-test-selection"), undefined);
  assert.equal(view.click("chart-test-point-1"), true);
  assert.equal(first.attrs.selected, true);
  assert.equal(view.node("chart-test-selection").attrs.name, "Point 1: 12");
  assert.equal(view.click("chart-test-point-2"), true);
  assert.equal(first.attrs.checked, false);
  assert.equal(first.attrs.selected, false);
  assert.equal(second.attrs.checked, true);
  assert.equal(second.attrs.selected, true);
  const value = view.node("chart-test-selection");
  assert.equal(value.attrs.name, "Point 2: 24");
  assert.equal(value.children[0].data, "Point 2: 24");

  assert.equal(view.node("chart-test-point-2"), second);
  assert.equal(view.node("chart-test"), canvas);
  assert.deepEqual(canvas.attrs.paintCommands, paint);
  assert.deepEqual(events, []);
  assert.equal(view.click("chart-test"), true);
  assert.equal(events.length, 1);
  assert.equal(events[0].target, canvas);
  assert.equal(second.attrs.selected, true);
});

test("Chart updates geometry and selection by slot and rejects retired point clicks", () => {
  const clicks = [];
  const view = mount({ width: 120, height: 140, values: [100, 200], onClick: () => clicks.push("old") });
  const canvas = view.node("chart-test");
  const point = "chart-test-point-2";
  const original = view.node(point);
  const bars = () => Array.from(commands(view), bar => [bar.x, bar.h]);
  assert.equal(view.click("chart-test"), true);
  assert.equal(view.click(point), true);
  view.update({
    values: [0, 400, 200],
    onClick: event => clicks.push([event.target.id, event.point]),
  });
  assert.deepEqual(bars(), [[50, 122], [88, 61]]);
  assert.equal(view.node(point), original);
  assert.equal(original.attrs.checked, true);
  assert.equal(original.attrs.name, "Point 2: 400");
  assert.equal(view.node("chart-test-selection").children[0].data, "Point 2: 400");
  assert.equal(view.dispatch("chart-test", "click", { targetNodeId: canvas.id, point: [0, 139.75] }), true);
  assert.deepEqual(clicks, ["old", [canvas.id, [0, 139.75]]]);
  assert.equal(original.attrs.checked, true);

  view.update({ values: [100, NaN, 200], onClick: undefined });
  assert.deepEqual(bars(), [[12, 61], [88, 122]]);
  assert.equal(view.node(point), undefined);
  assert.equal(view.node("chart-test-selection"), undefined);
  assert.equal(view.click("chart-test"), false);
  view.update({ values: [0, 30] });
  assert.deepEqual(bars(), [[50, 30]]);
  const current = view.node(point);
  assert.notEqual(current.id, original.id);
  assert.equal(view.dispatch(point, "click", { targetNodeId: original.id }), false);
  assert.equal(current.attrs.checked, false);
  assert.equal(view.node("chart-test-selection"), undefined);
  assert.equal(view.click(point), true);
  assert.equal(current.attrs.checked, true);
  assert.equal(view.node("chart-test-selection").attrs.name, "Point 2: 30");
  assert.equal(clicks.length, 2);
});
