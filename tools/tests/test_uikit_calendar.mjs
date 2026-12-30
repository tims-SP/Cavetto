// Solid component tests against the shared Scene in a VM. Real focus and rendered
// pixels are checked separately by tools/e2e/run-project-calendar.py.
import assert from "node:assert/strict";
import vm from "node:vm";
import { build } from "esbuild";
import { buildDefines, solidPlugin } from "../app-build.mjs";
import { render as mount } from "./uikit_scene.mjs";

function render(control, props, clock) {
  return mount(control, { id: "date", ...props }, clock);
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
// Opening on an empty or unavailable selection must still allow immediate grid navigation.
{
  const date = { year: 2024, month: 2, day: 29 };
  const view = render("DatePicker", {
    year: 2024, month: 2, date: null, onDateChange: () => assert.fail("focus must not commit"),
    isDateDisabled: day => day.day < 3, weekStartsOn: 6,
  });
  const focused = () => view.node("date-calendar-grid").children.flatMap(row => row.children)
    .filter(cell => cell.attrs.autoFocus).map(cell => cell.attrs.name);
  view.click("date");
  assert.deepEqual([...focused()], ["2024-02-03"]);
  assert(!view.node("date-calendar-day-3").attrs.selected);
  view.update({ date });
  assert.deepEqual([...focused()], ["2024-02-29"]);
  view.update({ isDateDisabled: day => day.day === 29 });
  assert.deepEqual([...focused()], ["2024-02-01"]);
  view.update({ month: 3 });
  assert.deepEqual([...focused()], ["2024-03-01"]);
  view.update({ isDateDisabled: () => true });
  assert.deepEqual([...focused()], []);
}
// A controlled picker page is a viewport. Browsing never reassigns the
// numeric value, even when the new month cannot represent that day.
for (const [year, value, dismiss] of [[2024, 15, false], [2024, 31, true], [2023, 31, false]]) {
  const changes = [];
  const view = render("DatePicker", {
    year, month: 1, value,
    onMonthChange: (year, month) => view.queueUpdate({ year, month }),
    onChange: day => changes.push(day), onDateChange: date => changes.push(date),
    isDateDisabled: date => date.day === 17,
  }, LocalClock);
  const label = year + "-01-" + value;
  const trigger = view.node("date");
  assert.equal(trigger.attrs.label, label);
  view.click("date");
  view.click("date-calendar-next");
  assert.equal(view.node("date-calendar-day-1").attrs.name, year + "-02-01");
  assert.equal(trigger.attrs.label, label);
  assert(!view.node("date-calendar-day-15").attrs.selected);
  assert.equal(view.click("date-calendar-day-17"), false);
  if (dismiss) assert(view.dispatch("date-dialog", "dismiss"));
  else view.click("date-cancel");
  assert.equal(view.node("date"), trigger);
  assert.equal(trigger.attrs.label, label);
  assert.deepEqual(changes, []);
  view.click("date");
  assert.equal(view.node("date-calendar-day-1").attrs.name, year + "-02-01");
  view.click("date-calendar-day-15");
  assert.deepEqual(changes.map(change => typeof change === "number" ? change : [change.year, change.month, change.day]),
    [[year, 2, 15], 15]);
  assert.equal(trigger.attrs.label, value === 15 ? year + "-02-15" : label);
  if (value !== 15) {
    view.update({ month: 3 });
    view.update({ value: 15 });
    assert.equal(trigger.attrs.label, year + "-02-15", "accept the month that was clicked");
    view.update({ value: null });
    assert.equal(trigger.attrs.label, "Pick a date");
  }
}
{
  const { node, click, update } = render("Calendar", {
    year: 2024, month: 1, selectedDay: 15, onSelectDay() {},
  });
  update({ month: 2 });
  assert.equal(node("date-day-15").attrs.name, "2024-02-15");
  assert(node("date-day-15").attrs.selected, "controlled single-month Calendar takes its page from the owner");
  click("date-day-16");
  assert(node("date-day-15").attrs.selected);
}

{
  const { node, update } = render("DatePicker", {
    year: 2023, month: 12, value: 23, onChange() {},
  });
  const trigger = node("date");
  update({ year: 2024, month: 1 });
  assert.equal(trigger.attrs.label, "2023-12-23");
  update({ mode: "range", range: null, onRangeChange() {} });
  assert.equal(trigger.attrs.label, "Pick a date range");
  update({ month: 2 });
  update({ mode: "single" });
  assert.equal(trigger.attrs.label, "2023-12-23", "a range page must not move the single selection");
  update({ month: 3, value: 27 });
  assert.equal(trigger.attrs.label, "2024-03-27", "a new external day uses the controlled month");
  update({ date: { year: 2020, month: 2, day: 29 }, onDateChange() {} });
  update({ month: 4, value: 11 });
  assert.equal(trigger.attrs.label, "2020-02-29");
  update({ date: null });
  assert.equal(trigger.attrs.label, "Pick a date");
}
// A day-only parent may retain its value while handling a choice in another month.
{
  const days = [];
  const { node, click, update } = render("Calendar", {
    selectedDay: 15, onSelectDay: day => days.push(day),
  }, LocalClock);
  click("date-next");
  const march = node("date-day-20");
  click("date-day-20");
  assert.deepEqual(days, [20]);
  assert(!node("date-day-15").attrs.selected, "the parent kept February 15");
  assert(!march.attrs.selected);
  update({ theme: "dark", selectedDay: 15 });
  update({ selectedDay: 20 });
  assert(node("date-day-20") === march, "same-month updates must keep the focused cell");
  assert(march.attrs.selected, "a delayed acceptance selects March 20");
  update({ weekStartsOn: 1 });
  assert(node("date-grid").children[0].children[4] === node("date-day-1"), "March starts on Friday");
  click("date-next");
  click("date-day-20");
  assert(node("date-day-20").attrs.selected, "choosing the same day number changes months");
  assert.deepEqual(days, [20, 20]);
}
{
  const { node, click, update } = render("DatePicker", {
    value: 15, onChange: day => update({ value: day }),
  }, LocalClock);
  click("date");
  click("date-calendar-next");
  click("date-calendar-day-20");
  assert.equal(node("date").attrs.label, "2024-03-20");
}
{
  const dates = [];
  const { node, click, update } = render("DatePicker", {
    value: 31, defaultDate: { year: 2024, month: 1, day: 31 },
    onDateChange: date => dates.push(date),
  });
  click("date");
  click("date-calendar-next");
  click("date-calendar-day-29");
  assert.equal(JSON.stringify(dates), JSON.stringify([{ year: 2024, month: 2, day: 29 }]));
  assert.equal(node("date").attrs.label, "2024-01-31");
  click("date");
  assert(node("date-calendar-day-31").attrs.selected);
  click("date-cancel");
  update({ value: 29 });
  assert.equal(node("date").attrs.label, "2024-02-29");
  update({ value: 28 });
  assert.equal(node("date").attrs.label, "2024-02-28");
}
for (const hidden of [{}, { date: null }, { mode: "range" }]) {
  const { node, click, update } = render("DatePicker", { year: 2026, month: 1, value: 15, onChange() {} });
  update({ month: 3 });
  assert.equal(node("date").attrs.label, "2026-01-15", "paging alone keeps the accepted date");
  update(hidden);
  update({ value: undefined });
  update({ month: 2 });
  update({ value: 15, date: undefined, mode: "single" });
  assert.equal(node("date").attrs.label, "2026-02-15");
  click("date");
  assert(node("date-calendar-day-15").attrs.selected);
  click("date-cancel");
  update({ month: 1, value: 31 });
  update(hidden);
  update({ value: undefined });
  update({ month: 2 });
  update({ value: 31, date: undefined, mode: "single" });
  assert.equal(node("date").attrs.label, "Pick a date", "February cannot restore January 31");
}
{
  const { node, click, update } = render("DatePicker", { value: 15, onChange() {} }, LocalClock);
  click("date");
  click("date-calendar-next");
  click("date-calendar-day-20");
  update({ value: 16 });
  update({ value: 20 });
  assert.equal(node("date").attrs.label, "2024-02-20", "an intervening selection retires the request");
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
{
  const dates = [];
  const { node, click } = render("Calendar", {
    mode: "range", year: 2024, month: 2,
    isDateDisabled: date => date.day === 27,
    onRangeChange: range => dates.push(range),
  });
  assert.equal(node("date-day-27").attrs.disabled, true);
  click("date-day-27");
  click("date-day-26");
  assert.equal(node("date-day-26").attrs.selected, true);
  click("date-day-29");
  assert.equal(dates.length, 0, "A range may not cross a disabled date");
  assert(node("date-range-unavailable"));
  click("date-day-25");
  assert.equal(JSON.stringify(dates), JSON.stringify([{
    start: { year: 2024, month: 2, day: 25 }, end: { year: 2024, month: 2, day: 26 },
  }]));
  assert.equal(node("date-day-25").attrs.selected, true);
  assert.equal(node("date-day-26").attrs.selected, true);
  assert(!node("date-day-29").attrs.selected);
  assert(!node("date-range-unavailable"));
}
{
  const dates = [];
  const { node, click, dispatch } = render("DatePicker", {
    mode: "range", range: null, onRangeChange: range => dates.push(range),
  }, LocalClock);
  click("date");
  click("date-calendar-day-29");
  click("date-calendar-next");
  click("date-cancel");
  assert.equal(dates.length, 0);
  assert(!node("date-dialog"));
  assert.equal(node("date").attrs.label, "Pick a date range");

  click("date");
  assert.equal(node("date-calendar-day-29").attrs.name, "2024-02-29");
  click("date-calendar-day-29");
  assert(dispatch("date-dialog", "dismiss"));
  assert.equal(dates.length, 0);
  assert(!node("date-dialog"));
  click("date");
  assert(!node("date-calendar-day-29").attrs.selected);
  click("date-calendar-day-29");
  click("date-calendar-next");
  click("date-calendar-day-1");
  assert.equal(JSON.stringify(dates), JSON.stringify([{
    start: { year: 2024, month: 2, day: 29 }, end: { year: 2024, month: 3, day: 1 },
  }]));
  assert.equal(node("date").attrs.label, "Pick a date range", "Parent did not accept the controlled update");
  assert(!node("date-dialog"));
}
{
  const { node, click } = render("DatePicker", {
    mode: "range",
    defaultRange: { start: { year: 9999, month: 12, day: 30 }, end: { year: 9999, month: 12, day: 31 } },
  });
  click("date");
  assert(node("date-calendar-next").attrs.disabled);
  assert.equal(node("date-calendar-day-30").attrs.autoFocus, true);
  assert(!node("date-calendar-day-31").attrs.autoFocus);
  click("date-calendar-day-31");
  click("date-calendar-day-31");
  assert.equal(node("date").attrs.label, "9999-12-31 – 9999-12-31");
  assert(!node("date-dialog"));
}
{
  const { node } = render("DatePicker", { mode: "range", range: null });
  assert.equal(node("date").attrs.disabled, true);
}

// Single and range selections have independent defaults and local commits.
{
  const defaultRange = { start: { year: 2023, month: 12, day: 31 }, end: { year: 2024, month: 1, day: 2 } };
  for (const defaultDate of [undefined, { year: 2024, month: 2, day: 29 }]) {
    const dates = [];
    const { node, click, update } = render("DatePicker", {
      mode: "range", defaultRange, defaultDate, onDateChange: date => dates.push(date),
    }, LocalClock);
    assert.equal(node("date").attrs.label, "2023-12-31 – 2024-01-02");
    update({ mode: "single" });
    assert.equal(node("date").attrs.label, defaultDate ? "2024-02-29" : "Pick a date");
    click("date");
    assert.equal(node("date-calendar-day-29").attrs.name, "2024-02-29");
    assert.equal(node("date-calendar-day-29").attrs.selected, !!defaultDate);
    click("date-calendar-day-27");
    update({ mode: "range" });
    assert.equal(node("date").attrs.label, "2023-12-31 – 2024-01-02");
    update({ mode: "single" });
    assert.equal(node("date").attrs.label, "2024-02-27");
    assert.equal(JSON.stringify(dates), JSON.stringify([{ year: 2024, month: 2, day: 27 }]));
  }
}
{
  const day = day => ({ year: 2024, month: 2, day });
  const { node, click, update } = render("Calendar", {
    defaultDate: day(29), defaultRange: { start: day(20), end: day(22) },
  }, LocalClock);
  update({ mode: "range" });
  assert(node("date-day-21").attrs.selected);
  assert(!node("date-day-29").attrs.selected);
  click("date-day-26");
  click("date-day-27");
  update({ mode: "single" });
  assert(node("date-day-29").attrs.selected);
  update({ mode: "range" });
  assert(node("date-day-26").attrs.selected && node("date-day-27").attrs.selected);
  assert(!node("date-day-21").attrs.selected);
}
for (const dismiss of [false, true]) {
  const dates = [];
  const { node, click, dispatch } = render("DatePicker", { onDateChange: date => dates.push(date) }, LocalClock);
  click("date");
  click("date-calendar-next");
  assert.equal(node("date-calendar-day-1").attrs.name, "2024-03-01");
  if (dismiss) assert(dispatch("date-dialog", "dismiss"));
  else click("date-cancel");
  assert(!node("date-dialog"));
  click("date");
  assert.equal(node("date-calendar-day-1").attrs.name, "2024-02-01");
  assert.equal(node("date").attrs.label, "Pick a date");
  assert.deepEqual(dates, []);
}
{
  const pages = [];
  const { node, click, update } = render("DatePicker", {
    year: 2024, month: 12, onMonthChange: (year, month) => pages.push([year, month]),
  }, LocalClock);
  click("date");
  click("date-calendar-next");
  update({ year: 2025, month: 1 });
  click("date-cancel");
  click("date");
  assert.equal(node("date-calendar-day-1").attrs.name, "2025-01-01");
  assert.deepEqual(pages, [[2025, 1]], "reopening must respect the parent's page without a second change");
}

// Both clicks target the same numeric node before the application tick.
function doubleClick(view, publicId) {
  const targetNodeId = view.node(publicId).id;
  const event = { publicId, targetNodeId, phase: "target", eventType: "click" };
  assert(view.dispatchEvents([{ ...event, sequence: 1 }, { ...event, sequence: 2 }]));
}
for (const control of ["DatePicker", "Calendar"]) {
  const picker = control === "DatePicker";
  const grid = picker ? "date-calendar" : "date";
  for (const controlled of [false, true]) {
    const calls = [];
    const view = render(control, {
      date: controlled ? { year: 2024, month: 2, day: 11 } : undefined,
      onDateChange: date => calls.push(["date", date.day]),
      onChange: day => calls.push(["day", day]),
      onSelectDay: day => calls.push(["day", day]),
    }, LocalClock);
    if (picker) view.click("date");
    doubleClick(view, grid + "-day-19");
    const single = [["date", 19], ["day", 19]];
    assert.deepEqual(calls, picker ? single : [...single, ...single]);
    if (picker) {
      assert(!view.node("date-dialog"));
      assert.equal(view.node("date").attrs.label, controlled ? "2024-02-11" : "2024-02-19");
    } else assert.equal(view.node("date-day-19").attrs.selected, !controlled);
  }
  for (const anchored of [false, true]) {
    const ranges = [];
    const view = render(control, {
      mode: "range", onRangeChange: range => ranges.push([range.start.day, range.end.day]),
    }, LocalClock);
    if (picker) {
      view.click("date");
      view.click(grid + "-day-3");
      doubleClick(view, "date-cancel");
      assert(!view.node("date-dialog"));
      assert.deepEqual(ranges, []);
      view.click("date");
    }
    if (anchored) view.click(grid + "-day-7");
    doubleClick(view, grid + "-day-19");
    assert.deepEqual(ranges, [[anchored ? 7 : 19, 19]]);
    if (picker) assert(!view.node("date-dialog"));
  }
  for (const accept of [true, false]) {
    const pages = [];
    const view = render(control, {
      year: 2024, month: 12, onMonthChange(year, month) {
        pages.push([year, month]);
        if (accept) view.queueUpdate({ year, month });
      },
    });
    if (picker) view.click("date");
    doubleClick(view, grid + "-next");
    assert.deepEqual(pages, [[2025, 1], [2025, accept ? 2 : 1]]);
    assert.equal(view.node(grid + "-day-1").attrs.name, accept ? "2025-02-01" : "2024-12-01");
  }
}

for (const control of ["Calendar", "DatePicker"]) {
  const ranges = [];
  const view = render(control, {
    mode: "range", year: 2024, month: 2,
    onMonthChange: (year, month) => view.queueUpdate({ year, month }),
    onRangeChange: ({ start, end }) => ranges.push([start.month, start.day, end.month, end.day]),
  });
  const picker = control === "DatePicker";
  const grid = picker ? "date-calendar" : "date";
  if (picker) view.click("date");
  view.click(grid + "-day-28");
  view.click(grid + "-next");
  assert.equal(view.node(grid + "-day-2").attrs.name, "2024-03-02");
  assert.deepEqual(ranges, [], "Paging must not commit the range");
  view.click(grid + "-day-2");
  assert.deepEqual(ranges, [[2, 28, 3, 2]], control + " preserves the draft across controlled paging");
  if (picker) assert(!view.node("date-dialog"));
}

// A range started before selection was disabled must not reach a later owner.
for (const interrupted of [{ disabled: true }, { onRangeChange: undefined }]) {
  const calls = [];
  const day = day => ({ year: 2024, month: 2, day });
  const view = render("Calendar", {
    mode: "range", range: { start: day(2), end: day(5) },
    onRangeChange: () => calls.push("old"),
  });
  view.click("date-day-16");
  view.update(interrupted);
  assert(view.node("date-day-18").attrs.disabled);
  view.click("date-day-18");
  view.update({ disabled: false, onRangeChange: ({ start, end }) => calls.push([start.day, end.day]) });
  assert(view.node("date-day-3").attrs.selected, "restore the committed range");
  view.click("date-day-18");
  assert.deepEqual(calls, [], "the first enabled click starts a fresh range");
  view.click("date-day-19");
  assert.deepEqual(calls, [[18, 19]]);
}

// Mount the SDK component with a real Solid owner that can replace its controlled
// range while the date dialog is open.
{
  const source = [
    'import { createSignal } from "solid-js";',
    'import { mount } from "./packages/cavetto-sdk/src/index.ts";',
    'import { DatePicker } from "./packages/ui-kit/solid/index.js";',
    'import { findById, getRoot } from "./shared/scene.js";',
    'import { createComponent } from "./renderers/solid.ts";',
    'const day = day => ({ year: 2024, month: 2, day });',
    'globalThis.node = id => findById(getRoot(), id);',
    'mount(() => {',
    '  const [range, setRange] = createSignal({ start: day(6), end: day(8) });',
    '  const [blocked, setBlocked] = createSignal(0);',
    '  globalThis.block = setBlocked;',
    '  globalThis.replaceRange = () => setRange({ start: day(10), end: day(12) });',
    '  return createComponent(DatePicker, { id: "controlled", mode: "range", get range() { return range(); },',
    '    isDateDisabled: date => date.day === blocked(), onRangeChange: setRange });',
    '});',
  ].join("\n");
  const { outputFiles: [bundle] } = await build({
    stdin: { contents: source, loader: "tsx", sourcefile: "calendar-range-test.tsx", resolveDir: process.cwd() },
    bundle: true, write: false, format: "iife", platform: "browser",
    conditions: ["browser", "module"], plugins: [solidPlugin(true)], define: buildDefines(true),
  });
  const context = vm.createContext({ console, performance, queueMicrotask, setTimeout, clearTimeout });
  new vm.Script(bundle.text).runInContext(context);
  context.__cavettoTick();
  const click = id => {
    assert(context.node(id));
    assert(context.__cavettoDispatchEvent({ publicId: id, eventType: "click" }));
    context.__cavettoTick();
  };
  click("controlled");
  click("controlled-calendar-day-28");
  context.replaceRange();
  context.__cavettoTick();
  assert.equal(context.node("controlled").attrs.label, "2024-02-10 – 2024-02-12");
  assert(context.node("controlled-calendar-day-11").attrs.selected);
  assert(!context.node("controlled-calendar-day-28").attrs.selected, "External update retired the old anchor");
  click("controlled-calendar-day-7");
  assert(context.node("controlled-dialog"), "A new start does not commit the range");
  click("controlled-calendar-day-9");
  assert.equal(context.node("controlled").attrs.label, "2024-02-07 – 2024-02-09");
  assert(!context.node("controlled-dialog"));

  click("controlled");
  click("controlled-calendar-day-15");
  context.block(15);
  context.__cavettoTick();
  assert(context.node("controlled-calendar-day-15").attrs.disabled);
  assert(!context.node("controlled-calendar-day-15").attrs.selected);
  assert(context.node("controlled-calendar-day-8").attrs.selected, "The committed range survives");
  click("controlled-calendar-day-17");
  click("controlled-calendar-day-18");
  assert.equal(context.node("controlled").attrs.label, "2024-02-17 – 2024-02-18");
  assert(!context.node("controlled-dialog"));
}

{
  const days = [];
  const view = render("Calendar", {
    year: 2024, month: 2, weekStartsOn: 0,
    onDateChange(date) {
      days.push(date.day);
      view.queueUpdate({ weekStartsOn: 1 });
    },
  });
  const day = "date-day-29";
  const original = view.node(day).id;
  doubleClick(view, day);
  assert.notEqual(view.node(day).id, original);
  assert.deepEqual(days, [29]);
  view.click(day);
  assert.deepEqual(days, [29, 29]);
}
console.log("UI_KIT_CALENDAR_CIVIL_DATE_OK");
