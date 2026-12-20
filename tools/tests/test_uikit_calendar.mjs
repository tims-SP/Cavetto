// Solid component tests against the shared Scene in a VM. Real focus and rendered
// pixels are checked separately by tools/e2e/run-project-calendar.py.
import assert from "node:assert/strict";
import vm from "node:vm";
import { build } from "esbuild";
import { solidPlugin } from "../app-build.mjs";

const { outputFiles: [bundle] } = await build({
  stdin: {
    contents: [
      'import { mount } from "./packages/cavetto-sdk/src/index.ts";',
      'import { createComponent } from "./renderers/solid.ts";',
      'import { getRoot } from "./shared/scene.js";',
      'import { Calendar, DatePicker, Chart } from "./packages/ui-kit/solid/data_content.tsx";',
      'globalThis.scene = getRoot;',
      'mount(() => createComponent({ Calendar, DatePicker, Chart }[globalThis.control], globalThis.props));',
    ].join("\n"),
    resolveDir: process.cwd(),
  },
  bundle: true, write: false, format: "iife", platform: "browser",
  conditions: ["browser", "module"], plugins: [solidPlugin(true)],
  define: { "process.env.NODE_ENV": '"production"' },
});
const script = new vm.Script(bundle.text);

function render(control, props, Clock = Date) {
  const ctx = vm.createContext({
    console, performance, queueMicrotask, setTimeout, clearTimeout,
    control, props: { id: "date", ...props }, Date: Clock,
  });
  script.runInContext(ctx);
  ctx.__cavettoTick();
  function node(id) {
    const queue = [ctx.scene()];
    while (queue.length) {
      const current = queue.pop();
      if (current.attrs?.id === id) return current;
      queue.push(...current.children);
    }
  }
  function click(id) {
    assert(node(id), id);
    ctx.__cavettoDispatchEvent({ publicId: id, eventType: "click" });
    ctx.__cavettoTick();
  }
  return { node, click };
}

for (const [year, month, locale, start, days, column] of [
  [1, 1, "en", 1, 31, 0],
  [1900, 2, "en", 0, 28, 4],
  [2000, 2, "zh-CN", undefined, 29, 1],
  [2024, 2, "en", 6, 29, 5],
  [2026, 4, "en", undefined, 30, 3],
  [9999, 12, "en", 1, 31, 2],
]) {
  const { node } = render("Calendar", { year, month, locale, weekStartsOn: start });
  const rows = node("date-grid").children;
  assert.equal(rows.length, 6);
  assert(rows.every(row => row.children.length === 7));
  assert.equal(rows[0].children[column], node("date-day-1"));
  assert(node("date-day-" + days));
  assert.equal(node("date-day-" + (days + 1)), undefined);
  assert.equal(node("date-prev").attrs.disabled, true, "Controlled month with no handler");
  assert.equal(node("date-next").attrs.disabled, true);
}

// Simulate local time close to the UTC date boundary. A no-argument constructor
// is the clock. Explicit dates retain ordinary Gregorian arithmetic.
class LocalClock extends Date {
  constructor(...args) {
    super(...(args.length ? args : [Date.UTC(2024, 2, 1, 1)]));
  }
  getFullYear() { return 2024; }
  getMonth() { return 1; }
}
{
  const { node, click } = render("Calendar", { isDateDisabled: d => d.day === 27 }, LocalClock);
  assert.equal(node("date-day-29").attrs.name, "2024-02-29");
  assert(!node("date-day-29").attrs.selected);
  click("date-day-27");
  assert(!node("date-day-27").attrs.selected);
  click("date-day-29");
  assert(node("date-day-29").attrs.selected);
  click("date-next");
  assert.equal(node("date-day-29").attrs.name, "2024-03-29");
  assert(!node("date-day-29").attrs.selected);
  click("date-prev");
  assert(node("date-day-29").attrs.selected);
}
{
  const { node, click } = render("DatePicker", { value: 27, onChange() {} }, LocalClock);
  click("date");
  click("date-calendar-next");
  click("date-cancel");
  assert.equal(node("date").attrs.label, "2024-02-27");
  assert(!node("date-dialog"));
}
{
  const { node, click } = render("DatePicker", { defaultDate: { year: 9999, month: 12, day: 31 } });
  click("date");
  assert(node("date-calendar-next").attrs.disabled);
  click("date-calendar-prev");
  click("date-calendar-day-30");
  assert.equal(node("date").attrs.label, "9999-11-30");
  assert(!node("date-dialog"));
}
{
  const { node, click } = render("Calendar", { defaultDate: { year: 1, month: 1, day: 1 } });
  assert(node("date-prev").attrs.disabled);
  click("date-prev");
  assert.equal(node("date-day-1").attrs.name, "0001-01-01");
}
{
  const chart = values => render("Chart", { values }).node("date").attrs.paintCommands;
  assert.equal(chart().length, 0, "An empty dataset must not invent bars");
  const bars = chart([NaN, -1, 0, Infinity, 100, 200]);
  assert.equal(bars.length, 2);
  assert.equal(bars[0].h, 61);
  assert.equal(bars[1].h, 122);
}
console.log("UI_KIT_CALENDAR_CIVIL_DATE_OK");
