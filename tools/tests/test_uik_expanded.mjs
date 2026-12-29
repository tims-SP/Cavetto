// Spec: docs/ui-kit/ADAPTATION_CONTRACT.md, docs/specs/scene-and-host.md.
// Compiled Solid/Scene semantic evidence, not OS keyboard or assistive-technology acceptance.
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { build } from "esbuild";

import { buildDefines, solidPlugin } from "../app-build.mjs";
const { outputFiles: [bundle] } = await build({
  stdin: {
    contents: [
      'import { mount } from "./packages/cavetto-sdk/src/index.ts";',
      'import { createSignal } from "solid-js";',
      'import { createComponent } from "./renderers/solid.ts";',
      'import { getRoot, getText, dispatchHostEvent } from "./shared/scene.js";',
      'import * as kit from "./packages/ui-kit/solid/index.js";',
      'Object.assign(globalThis, { scene: getRoot, text: getText, dispatch: dispatchHostEvent });',
      'const [open, setOpen] = createSignal(globalThis.initialOpen);',
      'globalThis.setOpen = setOpen;',
      'const props = globalThis.controlled ? { ...globalThis.props,',
      '  get open() { return open(); },',
      '  onOpenChange(next) { globalThis.changes.push(next); }',
      '} : globalThis.props;',
      'mount(() => createComponent(kit[globalThis.control], props));',
    ].join("\n"),
    resolveDir: process.cwd(),
  },
  bundle: true, write: false, format: "iife", platform: "browser",
  conditions: ["browser", "module"], plugins: [solidPlugin(true)],
  define: buildDefines(true),
});
const script = new vm.Script(bundle.text);

function render(control, props, controlled = false, initialOpen = false) {
  const ctx = vm.createContext({
    console, performance, queueMicrotask, setTimeout, clearTimeout,
    control, props, controlled, initialOpen, changes: [],
  });
  script.runInContext(ctx);
  ctx.__cavettoTick();
  const button = label => {
    const pending = [ctx.scene()];
    while (pending.length) {
      const node = pending.pop();
      if (node.name === "button" && ctx.text(node) === label) return node;
      pending.push(...node.children);
    }
    assert.fail("Missing trigger: " + label);
  };
  return {
    button,
    text: () => ctx.text(ctx.scene()),
    changes: () => Array.from(ctx.changes),
    click(label) {
      assert.equal(ctx.dispatch({ targetNodeId: button(label).id, eventType: "click" }), true);
      ctx.__cavettoTick();
    },
    setOpen(open) {
      ctx.setOpen(open);
      ctx.__cavettoTick();
    },
  };
}

// The first or second tick is only one ULP of the distant origin away from zero.
const extent = 2 ** 120, gap = 2 ** 68;
for (const [min, max, value, button, expected, step = 0.1] of [
  [-extent, extent, gap / 4, "+", gap, extent + gap],
  [-extent, extent, 3 * gap / 4, "+", gap, extent + gap],
  [-extent, extent, 5 * gap / 4, "−", gap, extent + gap],
  [-extent, extent, -gap / 4, "+", gap, extent + gap],
  [-extent, extent, gap, "−", -extent, extent + gap],
  [-extent, extent, gap, "+", extent, extent + gap],
  [-extent, extent, gap / 4, "+", gap, (extent + gap) / 2],
  [-extent, extent, 5 * gap / 4, "−", gap, (extent + gap) / 2],
  [-1, 1e40, 1e18, "−", -1, 1e40],
  [-1, 1e40, 1e40, "−", -1, 1e40],
  [-1e36, 1e36, 0, "+", 7579362625982038000, 1.5e20],
  [1, Number.MAX_VALUE, Number.MAX_VALUE, "−", Number.MAX_VALUE - 2 ** 971, 1.5 * 2 ** 971],
  [1.1, Number.MAX_VALUE, Number.MAX_VALUE, "−", Number.MAX_VALUE - 2 ** 971, 1.5 * 2 ** 971],
  [0, 1.79e308, 1.6e308, "−", 1e308, 1e308],
  [0, 1.79e308, 1.79e308, "−", 1e308, 1e308],
  [0, 1.79e308, 1.78e308, "−", 17 * 1e307, 1e307],
  [0, 1.79e308, 1.6e308, "+", 1.79e308, 1e308],
  [0, 1e15 + 4, 1e15, "+", 1e15 + 0.2, 0.3],
  [0, 1e15 + 4, 1e15, "−", 1e15 - 0.1, 0.3],
  [0, 1e15 + 4, 1e15 + 0.2, "+", 1e15 + 0.5, 0.3],
  [0, 1e15 + 4, 1e15 + 0.2, "−", 1e15 - 0.1, 0.3],
  [-1e15 - 2, 0, -1e15, "−", -1e15 - 0.2, 0.3],
  [-1e15 - 2, 0, -1e15 - 0.2, "−", -1e15 - 0.5, 0.3],
  [-1e15 - 2, 0, -1e15 - 0.2, "+", -1e15 + 0.1, 0.3],
  [0, 1.5e15 + 4, 1.5e15 + 0.2, "+", 1.5e15 + 0.6, 0.3],
  [0, 2 ** 51 + 4, 2 ** 51, "+", 2 ** 51 + 0.5, 0.3],
  [-1e16, 1e16, 0, "−", -1, 3],
  [-1e16, 1e16, 0, "+", 2, 3],
  [-1e21, 1e21 + 262144, 1e21 - 262144, "−", 1e21 - 393216, 200000],
  [-1e21, 1e21 + 262144, -1e21 + 262144, "+", -1e21 + 393216, 200000],
  [0, 1, 0.3, "+", 0.4],
  [0, 1, 0.3, "−", 0.2],
  [0, 1, 0.1 + 0.2, "+", 0.4],
  [0, 1, 0.1 + 0.2, "−", 0.2],
  [0, 2, 3 * 0.3, "+", 1.2, 0.3],
  [-0.3, 1, -0.3 + 0.1, "−", -0.3],
  [-1, 1, -1 + 9 * 0.1, "−", -0.1],
  [-1, 1, 0.10000000000000002, "−", 0.1],
  [0, 600_000_000_000_002, 600_000_000_000_000.25, "+", 600_000_000_000_000.5, 0.5],
  [0, 600_000_000_000_002, 600_000_000_000_000.125, "−", 600_000_000_000_000, 0.5],
  [0, 2 ** 50 + 2, 2 ** 50 + 0.25, "+", 2 ** 50 + 0.5, 0.5],
  [0, 2 ** 50 + 2, 2 ** 50 + 0.25, "−", 2 ** 50, 0.5],
  [0, 2 ** 50 + 2, 2 ** 50 + 0.5, "+", 2 ** 50 + 1, 0.5],
  [-(2 ** 51), 100, 0.25, "−", 0, 0.5],
  [-(2 ** 51), 100, 0, "−", -0.2, 0.3],
  [-(2 ** 51), 100, 0, "+", 0.1, 0.3],
  [-(2 ** 51), 100, 0.1, "−", -0.2, 0.3],
  [-(2 ** 51), 100, 0.1, "+", 0.4, 0.3],
  [-(2 ** 50) - 0.2, 100, 0, "−", -0.3, 0.3],
  [-(2 ** 50) - 0.2, 100, 0.25, "+", 0.3, 0.3],
  [-(2 ** 50) - 0.8, 100, 0.25, "+", 0.3, 1.7],
  [-(2 ** 51), 100, 0, "+", 0.4, 2 ** 50 + 0.2],
  [-0.1, 2 ** 51, 0, "+", 2 ** 50 - 0.1, 2 ** 50],
  [-(2 ** 51), 0.25, 0.1, "+", 0.25, 0.3],
  [-(2 ** 51), 0.25, 0.25, "−", 0.1, 0.3],
  [-(2 ** 52), 100, 1, "+", 1.5, 0.5],
  [-(2 ** 52), 100, 1, "−", 0.5, 0.5],
  [-450_359_962_737_049.6, 100, -3, "−", -3.7, 0.7],
  [-450_359_962_737_049.6, 100.0001, -3.05, "+", -3, 0.7],
  [-450_359_962_737_049.6, 100.0001, -2.95, "−", -3, 0.7],
  [0, 2 ** 49 + 10, 2 ** 49 + 0.25, "+", 2 ** 49 + 0.375, 0.1],
  [1.1, 1.3, 1.2, "+", 1.3],
  [10, 11, 10.1, "+", 10.2],
  [10, 11, 10.3, "−", 10.2],
  [-10.2, -10, -10.1, "+", -10],
  [10, 11, 10.15, "−", 10.1],
  [10, 11, 10.15, "+", 10.2],
  [10, 10.25, 10.2, "+", 10.25],
  [10, 10.25, 10.25, "−", 10.2],
  [-(2 ** 53), 2 ** 53, 0, "+", 1 - Number.EPSILON, 1 + Number.EPSILON],
  [-(2 ** 53), 2 ** 53, 0, "−", -2 * Number.EPSILON, 1 + Number.EPSILON],
  [-(2 ** 53), 2 ** 53, 1 - Number.EPSILON, "+", 2, 1 + Number.EPSILON],
  [-(2 ** 53), 2 ** 53, 3, "−", 2, 1 + Number.EPSILON],
  [-(2 ** 51), 2 ** 51, 0.875, "−", 0.5416666666666666, 1 / 3],
  [-(2 ** 51), 2 ** 51, 0.5416666666666666, "−", 0.20833333333333331, 1 / 3],
  [-Number.MAX_SAFE_INTEGER, 10, 1, "+", 2, 1],
  [-Number.MAX_SAFE_INTEGER, 10, 9.5, "+", 10, 1],
  [-Number.MAX_SAFE_INTEGER, 10.5, 9.5, "+", 10, 1],
  [-Number.MAX_SAFE_INTEGER, 10.5, 10, "+", 10.5, 1],
  [-Number.MAX_SAFE_INTEGER, 10.5, 10.5, "−", 10, 1],
  [-Number.MAX_SAFE_INTEGER, 10, 4.5, "−", 4, 1],
  [-Number.MAX_SAFE_INTEGER, 10, -1.5, "+", -1, 3],
  [-Number.MAX_SAFE_INTEGER, 10, -1.5, "−", -4, 3],
  [-Number.MAX_SAFE_INTEGER, 10, 3, "−", 2, 1],
  [-Number.MAX_SAFE_INTEGER, 10, 7, "+", 8, 3],
  [-Number.MAX_SAFE_INTEGER, 10, 7, "−", 5, 3],
  [-Number.MAX_SAFE_INTEGER, 10, 8, "+", 10, 3],
  [-Number.MAX_SAFE_INTEGER, 10, 10, "−", 8, 3],
]) {
  test(`Slider moves from ${value} to ${expected} with one ${button} click`, () => {
    const changes = [];
    const view = render("Slider", {
      min, max, value, step, onValueChange: next => changes.push(next),
    });
    const before = view.text();
    assert(before.includes(String(value)), "current value must be visible");
    view.click(button);
    assert.deepEqual(changes, [expected]);
    assert.equal(view.text(), before, "controlled value waits for the parent");
  });
}

test("Slider rejects an out-of-range controlled value instead of showing a different endpoint", () => {
  for (const value of [-1, 101]) {
    const changes = [];
    const view = render("Slider", { min: 0, max: 100, value, onValueChange: v => changes.push(v) });
    assert.match(view.text(), /Invalid slider range/);
    assert.deepEqual(changes, []);
  }
});

test("Uncontrolled Slider traverses thirds in both directions without a phantom tick", () => {
  const changes = [];
  const view = render("Slider", {
    min: 0, max: 1, step: 1 / 3, onValueChange: next => changes.push(next),
  });
  for (const button of ["−", "−", "−", "+", "+", "+"]) view.click(button);
  assert.deepEqual(changes, [2 / 3, 1 / 3, 0, 1 / 3, 2 / 3, 1]);
});

test("Uncontrolled Slider steps back from its own update across a wide integer range", () => {
  const changes = [];
  const view = render("Slider", {
    min: -Number.MAX_SAFE_INTEGER, max: 100, step: 1, onValueChange: next => changes.push(next),
  });
  view.click("+");
  assert(view.text().includes("51"));
  view.click("−");
  assert(view.text().includes("50"));
  assert.deepEqual(changes, [51, 50]);
});

test("Uncontrolled Slider advances past the scaled integer limit and back from a short end", () => {
  const changes = [];
  const view = render("Slider", {
    min: 1e15 - 0.1, max: 1e15 + 0.6, step: 0.3, onValueChange: next => changes.push(next),
  });
  for (const button of ["+", "+", "+", "−", "−", "−"]) view.click(button);
  assert.deepEqual(changes, [1e15 + 0.2, 1e15 + 0.5, 1e15 + 0.6, 1e15 + 0.5, 1e15 + 0.2, 1e15 - 0.1]);
});

test("Uncontrolled Slider keeps the decimal grid anchored to a distant minimum", () => {
  const changes = [];
  const view = render("Slider", {
    min: -(2 ** 51), max: 100, step: 0.3, onValueChange: next => changes.push(next),
  });
  view.click("+");
  assert(view.text().includes("50.2"));
  view.click("−");
  assert(view.text().includes("49.9"));
  assert.deepEqual(changes, [50.2, 49.9]);
});

function expectOpen(view, label, open) {
  const trigger = view.button(label);
  assert.equal(trigger.name, "button");
  assert.equal(trigger.attrs.expanded, open, label + " expanded state");
}

test("Collapsible uncontrolled trigger follows initial, opened and closed content", () => {
  const view = render("Collapsible", { id: "details", title: "Details", children: "BODY" });
  const trigger = view.button("Details");
  expectOpen(view, "Details", false);
  assert(!view.text().includes("BODY"));
  view.click("Details");
  expectOpen(view, "Details", true);
  assert(view.text().includes("BODY"));
  assert.equal(view.button("Details"), trigger, "the same trigger projects the new state");
  view.click("Details");
  expectOpen(view, "Details", false);
  assert(!view.text().includes("BODY"));
});

test("Collapsible initial open prop projects true", () => {
  const view = render("Collapsible", { title: "Initially open", open: true, children: "BODY" });
  expectOpen(view, "Initially open", true);
  assert(view.text().includes("BODY"));
});

test("Collapsible controlled getter waits for parent echo and reacts to owner updates", () => {
  const view = render("Collapsible", { title: "Controlled", children: "BODY" }, true, false);
  expectOpen(view, "Controlled", false);
  view.click("Controlled");
  assert.deepEqual(view.changes(), [true]);
  expectOpen(view, "Controlled", false);
  assert(!view.text().includes("BODY"), "callback alone cannot change a controlled open prop");
  view.setOpen(true);
  expectOpen(view, "Controlled", true);
  assert(view.text().includes("BODY"));
  view.click("Controlled");
  assert.deepEqual(view.changes(), [true, false]);
  expectOpen(view, "Controlled", true);
  assert(view.text().includes("BODY"), "parent may decline the close request");
  view.setOpen(false);
  expectOpen(view, "Controlled", false);
  assert(!view.text().includes("BODY"));
});

test("Accordion default value and internal controlled children remain mutually exclusive", () => {
  // Accordion publicly has defaultValue, not a controlled value/onValueChange API.
  const view = render("Accordion", { id: "sections", defaultValue: "a", items: [
    { value: "a", title: "Alpha", content: "BODY_A" },
    { value: "b", title: "Beta", content: "BODY_B" },
  ] });
  expectOpen(view, "Alpha", true);
  expectOpen(view, "Beta", false);
  assert(view.text().includes("BODY_A") && !view.text().includes("BODY_B"));
  view.click("Beta");
  expectOpen(view, "Alpha", false);
  expectOpen(view, "Beta", true);
  assert(!view.text().includes("BODY_A") && view.text().includes("BODY_B"));
  view.click("Beta");
  expectOpen(view, "Alpha", false);
  expectOpen(view, "Beta", false);
  assert(!view.text().includes("BODY_A") && !view.text().includes("BODY_B"));
  view.click("Alpha");
  expectOpen(view, "Alpha", true);
  expectOpen(view, "Beta", false);
});
