// Spec: docs/design-system/INTERACTION_MODEL.md, docs/ui-kit/COMPONENT_CATALOG.md.
// Solid/Scene regressions. Host focus movement and accessibility need separate input checks.
// Run with node --experimental-strip-types --test tests/ts/run-uikit-controls.ts.
import assert from "node:assert/strict";
import test from "node:test";
import { themes } from "../../packages/ui-kit/tokens.js";
import { render } from "../../tools/tests/uikit_scene.mjs";

for (const control of ["Checkbox", "Switch", "Toggle", "Button"]) {
  test(control + " leaves the label available when the explicit name is empty", () => {
    const view = render(control, { id: "control", label: "Keep", name: "" });
    const node = view.node("control");
    assert.equal(node.attrs.label, "Keep");
    assert.equal(Object.hasOwn(node.attrs, "name"), false);
    view.update({ name: "Keep selection", label: "Pin" });
    assert.equal(node.attrs.name, "Keep selection");
    assert.equal(node.attrs.label, "Pin");
    view.update({ name: "" });
    assert.equal(Object.hasOwn(node.attrs, "name"), false);
    assert.equal(node.attrs.label, "Pin");
    view.update({ name: "  \t " });
    assert.equal(Object.hasOwn(node.attrs, "name"), false);
    view.update({ name: undefined, label: 0 });
    assert.equal(Object.hasOwn(node.attrs, "name"), false);
    assert.equal(node.attrs.label, 0);
  });
}

for (const component of ["Checkbox", "Switch"]) {
  test(component + " ignores a checked value already applied earlier in the batch", () => {
    const changes: boolean[] = [];
    const view = render(component, {
      id: "flag", checked: false, onCheckedChange: (checked: boolean) => changes.push(checked),
    });
    view.queueUpdate({ checked: true });
    view.dispatch("flag", "change", { checked: true });
    assert.deepEqual(changes, []);
    view.dispatch("flag", "change", { checked: false });
    assert.equal(view.node("flag").attrs.checked, true);
    view.click("flag");
    assert.deepEqual(changes, [false, false]);
  });
}

test("Compact companion controls keep a minimum target and expose the purpose of symbols", () => {
  const title = render("TitleBar", { id: "window", onMinimize() {}, onMaximize() {}, onClose() {} });
  const toolbar = render("Toolbar", { items: [{ id: "plus", label: "+", name: "Add note" }] });
  const tree = render("TreeView", {
    id: "tree", items: [{ id: "a", label: "A", children: [{ id: "b", label: "B" }] }],
  });
  const top = render("TopBar", { id: "top", canGoBack: true, onBack() {} });
  for (const target of [
    title.node("window-min-btn"), title.node("window-max-btn"), title.node("window-close-btn"),
    toolbar.node("plus"), tree.node("tree-toggle-a"), tree.node("tree-item-a"), top.node("top-back"),
  ]) {
    assert.ok(target.attrs.minWidth >= 24 && target.attrs.minHeight >= 24, target.attrs.id);
  }
  assert.equal(title.node("window-min-btn").attrs.name, "Minimize window");
  assert.equal(title.node("window-max-btn").attrs.name, "Maximize window");
  assert.equal(title.node("window-close-btn").attrs.name, "Close window");
  assert.equal(toolbar.node("plus").attrs.name, "Add note");
  toolbar.update({ items: [{ id: "plus", label: "New", name: "  " }] });
  assert.equal(toolbar.node("plus").attrs.name, undefined);
  assert.equal(toolbar.node("plus").children[0].data, "New");
});

test("Command keeps its first active occurrence through a queued reorder", () => {
  for (const start of ["initial", "search", "escape"]) {
    const calls: string[] = [];
    const alpha = { label: "Alpha", onSelect: () => calls.push("alpha") };
    const beta = { label: "Beta", onSelect: () => calls.push("beta") };
    const view = render("Command", { id: "cmd", items: [alpha, beta] });
    const key = (key: string) => view.dispatch("cmd-input", "command", { key });
    const input = view.node("cmd-input");
    if (start !== "initial") key("down");
    if (start === "search") view.dispatch("cmd-input", "input", { value: "a" });
    if (start === "escape") key("escape");
    assert.equal(input.attrs.description, "Alpha, 1 of 2", start);
    view.queueUpdate({ items: [beta, alpha] });
    key("enter");
    assert.deepEqual(calls, ["alpha"], start);
    assert.equal(view.node("cmd-input"), input);
    assert.equal(input.attrs.description, "Alpha, 2 of 2", start);
  }
});

test("Command keeps generated names distinct from literal commands", () => {
  const literal = "Open, 1 of 4";
  const labels = ["Open", "Open", literal, "Option " + literal];
  const view = render("Command", { id: "cmd", items: labels.map(label => ({ label })) });
  const input = view.node("cmd-input");
  const names = () => Array.from(view.node("cmd-list").children,
    (row: { attrs?: { name?: string } }) => row.attrs?.name).filter(Boolean);
  assert.deepEqual(names(), ["Option Option " + literal, "Open, 2 of 4", literal, "Option " + literal]);
  assert.equal(input.attrs.description, names()[0]);
  view.dispatch("cmd-input", "input", { value: "1 of" });
  assert.deepEqual(names(), [literal, "Option " + literal]);
  view.dispatch("cmd-input", "command", { key: "escape" });
  view.update({ items: [{ label: " " }, { label: "1 of 2" }] });
  assert.deepEqual(names(), ["Option 1 of 2", "1 of 2"]);
  assert.equal(input.attrs.description, "Option 1 of 2");
});

test("Command keeps the fallback active when the default becomes available again", () => {
  const calls: string[] = [];
  const first = { label: "First", disabled: false, onSelect: () => calls.push("first") };
  const next = { label: "Next", onSelect: () => calls.push("next") };
  const view = render("Command", { id: "cmd", items: [first, next] });
  const input = view.node("cmd-input");
  first.disabled = true;
  view.update({ items: [first, next] });
  assert.equal(input.attrs.description, "Next, 2 of 2");
  first.disabled = false;
  view.update({ items: [first, next] });
  assert.equal(input.attrs.description, "Next, 2 of 2");
  assert.deepEqual(calls, []);
  view.dispatch("cmd-input", "command", { key: "enter" });
  view.dispatch("cmd-input", "command", { key: "up" });
  view.dispatch("cmd-input", "command", { key: "enter" });
  assert.deepEqual(calls, ["next", "first"]);
});

test("Select uses the current label once for an unnamed trigger", () => {
  const view = render("Select", {
    id: "pick", name: "", options: ["First", "Second"], placeholder: "Choose a row",
  });
  const trigger = view.node("pick-trigger");
  assert.equal(trigger.attrs.name, "Choose a row");
  assert.equal(trigger.attrs.description, undefined);
  view.click("pick-trigger");
  view.click("pick-option-Second");
  assert.equal(trigger.attrs.name, "Second");
  view.update({ name: "Row", options: [{ value: "Second", label: "Revised" }] });
  assert.equal(trigger.attrs.name, "Row");
  assert.equal(trigger.attrs.description, "Revised");
  view.update({ name: "" });
  assert.equal(trigger.attrs.name, "Revised");
  assert.equal(trigger.attrs.description, undefined);
});

test("Select distinguishes matching labels as options move or become unique", () => {
  const changes: string[] = [];
  const a = { value: "a", label: "North" };
  const b = { value: "b", label: "North" };
  const view = render("Select", {
    id: "pick", options: [a, b], onChange: (value: string) => changes.push(value),
  });
  const trigger = view.node("pick-trigger");
  view.click("pick-trigger");
  assert.equal(view.node("pick-option-a").attrs.name, "North, 1 of 2");
  assert.equal(view.node("pick-option-b").attrs.name, "North, 2 of 2");
  view.click("pick-option-b");
  assert.equal(trigger.attrs.name, "North, 2 of 2");
  assert.equal(trigger.children[0].data, "North ⌄");
  view.click("pick-trigger");
  const selected = view.node("pick-option-b");
  view.update({ name: "Region", options: [b, "South", a] });
  assert.equal(view.node("pick-option-b"), selected);
  assert.equal(selected.attrs.selected, true);
  assert.equal(selected.attrs.name, "North, 1 of 3");
  assert.equal(trigger.attrs.name, "Region");
  assert.equal(trigger.attrs.description, selected.attrs.name);
  view.click("pick-option-a");
  assert.equal(trigger.attrs.description, "North, 3 of 3");
  view.update({ options: [a, { ...b, label: "East" }] });
  assert.equal(trigger.attrs.description, "North");
  assert.deepEqual(changes, ["b", "a"]);
});

test("Combobox uses the same position for a filtered duplicate and the selected value", () => {
  const view = render("Combobox", {
    id: "region", name: "Region", options: [
      "West", { value: "a", label: "North" }, { value: "b", label: "North" },
    ],
  });
  const input = view.node("region").children.find((node: { attrs?: { role?: string } }) =>
    node.attrs?.role === "textbox");
  view.dispatchEvents({ targetNodeId: input.id, eventType: "input", value: "north", inputEpoch: 1 });
  view.click("region-select-trigger");
  assert.equal(view.node("region-select-option-West"), undefined);
  assert.equal(view.node("region-select-option-b").attrs.name, "North, 3 of 3");
  view.click("region-select-option-b");
  const trigger = view.node("region-select-trigger");
  assert.equal(trigger.attrs.description, "North, 3 of 3");
  view.dispatchEvents({ targetNodeId: input.id, eventType: "input", value: "west", inputEpoch: 2 });
  assert.equal(trigger.attrs.description, "North, 3 of 3");
});

test("Combobox reserves literal option names before adding positions", () => {
  const a = { value: "a", label: "North" };
  const b = { value: "b", label: "North" };
  const literal = { value: "c", label: "North, 1 of 4" };
  const changes: string[] = [];
  const view = render("Combobox", {
    id: "region", options: [a, b, literal, "West"], onChange: (value: string) => changes.push(value),
  });
  const input = view.node("region").children.find((node: { attrs?: { role?: string } }) =>
    node.attrs?.role === "textbox");
  view.click("region-select-trigger");
  const first = view.node("region-select-option-a");
  const name = first.attrs.name;
  assert.notEqual(name, literal.label);
  assert.equal(view.node("region-select-option-c").attrs.name, literal.label);
  assert.equal(view.node("region-select-option-b").attrs.name, "North, 2 of 4");
  assert.equal(first.children[0].data, "North");
  view.dispatchEvents({ targetNodeId: input.id, eventType: "input", value: "north", inputEpoch: 1 });
  assert.equal(view.node("region-select-option-a").attrs.name, name);
  view.click("region-select-option-a");
  const trigger = view.node("region-select-trigger");
  assert.equal(trigger.attrs.name, name);
  view.update({ options: [literal, b, a, "West"] });
  assert.equal(trigger.attrs.name, "North, 3 of 4");
  assert.deepEqual(changes, ["a"]);
});

test("Select keeps blank values selectable and a blank label has a live name", () => {
  const changes: string[] = [];
  const second = { value: "Left", label: "  " };
  const view = render("Select", {
    id: "pick", options: ["", second], onChange: (value: string) => changes.push(value),
  });
  const trigger = view.node("pick-trigger");
  view.click("pick-trigger");
  const empty = view.node("pick-option-");
  assert.equal(empty.attrs.name, "Option 1 of 2");
  assert.equal(view.node("pick-option-Left").attrs.name, "Left");
  view.update({ options: [second, "", "Other"] });
  assert.equal(view.node("pick-option-"), empty);
  assert.equal(empty.attrs.name, "Option 2 of 3");
  view.click("pick-option-");
  assert.equal(trigger.attrs.name, "Option 2 of 3");
  view.update({ name: "Alignment", options: ["", second] });
  assert.equal(trigger.attrs.name, "Alignment");
  assert.equal(trigger.attrs.description, "Option 1 of 2");
  view.click("pick-trigger");
  assert.equal(view.node("pick-option-").attrs.selected, true);
  view.click("pick-option-Left");
  assert.equal(trigger.attrs.description, "Left");
  view.update({ name: "  " });
  assert.equal(trigger.attrs.name, "Left");
  assert.equal(trigger.attrs.description, undefined);
  assert.deepEqual(changes, ["", "Left"]);
});

test("Tabs preserves a live target and reads the latest disabled state", () => {
  const changes: string[] = [];
  const first = { value: "a", label: "First" };
  const second = { value: "b", label: "Second" };
  const tabs = render("Tabs", {
    id: "pages", value: "a", items: [first, second],
    onValueChange: (value: string) => changes.push(value),
  });
  const targetNodeId = tabs.node("pages-b").id;
  assert.equal(tabs.node("pages-b").attrs.name, "Second");
  tabs.update({ items: [{ ...second, label: "New" }, { ...first }] });
  assert.equal(tabs.node("pages-b").id, targetNodeId);
  assert.equal(tabs.node("pages-b").children[0].data, "New");
  assert.equal(tabs.node("pages-b").attrs.name, "New");
  tabs.update({ items: [{ ...second, label: 0 }, first] });
  assert.equal(tabs.node("pages-b").attrs.name, "0");
  assert.equal(tabs.node("pages-b").children[0].data, "0");
  tabs.update({ items: [{ ...second, label: "" }, first] });
  assert.equal(tabs.node("pages-b").attrs.name, "b", "a blank tab still needs a keyboard label");
  assert.equal(tabs.node("pages-b").id, targetNodeId);
  assert.equal(tabs.node("pages-b").children.map((child: { data?: string }) => child.data).join(""), "");
  tabs.click("pages-a");
  tabs.dispatch("pages-b", "click", { targetNodeId });
  assert.equal(tabs.node("pages-a").attrs.selected, true);
  tabs.update({ items: [first, { ...second, disabled: true }] });
  assert.equal(tabs.node("pages-b").id, targetNodeId);
  assert.equal(tabs.click("pages-b"), false);
  tabs.update({ items: [second, first], value: "b" });
  tabs.click("pages-b");
  assert.deepEqual(changes, ["b"]);
  tabs.update({ items: [first] });
  tabs.update({ items: [first, second], value: "a" });
  assert.equal(tabs.dispatch("pages-b", "click", { targetNodeId }), false);
  tabs.click("pages-b");
  assert.deepEqual(changes, ["b", "b"]);
});

test("Tabs keeps the accessible name of a custom tab with its current item", () => {
  const changes: string[] = [];
  const home = { value: "home", label: "Home" };
  const tabs = render("Tabs", {
    id: "pages", items: [home], onValueChange: (value: string) => changes.push(value),
  });
  const icon = tabs.createElement("image");
  const search = { value: "find", label: icon, name: "Search" };
  tabs.update({ items: [home, { ...search, disabled: true }] });
  const tab = tabs.node("pages-find");
  assert.equal(tab.attrs.name, "Search");
  assert.equal(tab.children[0], icon);
  tabs.click("pages-find");
  assert.deepEqual(changes, []);
  tabs.update({ items: [{ ...search, name: "Find in page" }, home] });
  assert.equal(tabs.node("pages-find"), tab);
  assert.equal(tab.attrs.name, "Find in page");
  tabs.click("pages-find");
  assert.equal(tab.attrs.selected, true);
  assert.deepEqual(changes, ["find"]);
  tabs.update({ items: [{ ...search, label: "Find", name: "  " }] });
  assert.equal(tab.attrs.name, "Find");
  tabs.update({ items: [{ value: "find", label: ["Full", " text"] }] });
  assert.equal(tab.attrs.name, undefined, "rich text can supply the name from its children");
});

test("Tabs keeps an uncontrolled fallback when an unavailable option returns", () => {
  const first = { value: "", label: "First" };
  const second = { value: "b", label: "Second" };
  for (const unavailable of [[first], [first, { ...second, disabled: true }]]) {
    const changes: string[] = [];
    const tabs = render("Tabs", {
      id: "pages", items: [first, second], onValueChange: (value: string) => changes.push(value),
    });
    tabs.click("pages-b");
    assert.equal(tabs.node("pages-b").attrs.selected, true);
    tabs.update({ items: unavailable });
    assert.equal(tabs.node("pages-").attrs.selected, true);
    tabs.update({ items: [second, first] });
    assert.equal(tabs.node("pages-").attrs.selected, true);
    assert.equal(tabs.node("pages-b").attrs.selected, false);
    assert.deepEqual(changes, ["b"], "fallback is not a new user choice");
    tabs.click("pages-b");
    assert.equal(tabs.node("pages-b").attrs.selected, true);
    assert.deepEqual(changes, ["b", "b"]);
  }
});

test("Disabled companion choices ignore pending activation and leave the sheet open", () => {
  const changes: Array<string | boolean> = [];
  const item = { id: "sync", label: "Sync", onSelect: () => changes.push("sync") };
  const blocked = { ...item, disabled: true };
  const bar = render("BottomTabBar", {
    id: "bar", items: [item], onChange: (id: string) => changes.push(id),
  });
  const sheet = render("ActionSheet", {
    id: "sheet", open: true, actions: [item], onOpenChange: (open: boolean) => changes.push(open),
  });
  const tab = bar.node("bar-sync");
  const action = sheet.node("sync");
  bar.queueUpdate({ items: [blocked] });
  sheet.queueUpdate({ actions: [blocked] });
  bar.click("bar-sync");
  sheet.click("sync");
  assert.deepEqual(changes, []);
  assert.equal(tab.attrs.disabled, true);
  assert.equal(action.attrs.disabled, true);
  for (const button of [tab, action, sheet.node("sheet-cancel")]) {
    assert.ok(button.attrs.minWidth >= 24 && button.attrs.minHeight >= 24, button.attrs.id);
  }
  bar.update({ items: [item] });
  sheet.update({ actions: [item] });
  assert.equal(bar.node("bar-sync"), tab);
  assert.equal(sheet.node("sync"), action);
  bar.click("bar-sync");
  sheet.click("sync");
  assert.deepEqual(changes, ["sync", "sync", false]);
});

test("BottomTabBar ignores the active tab and keeps identity across badge changes", () => {
  const changes: string[] = [];
  const home = { id: "home", label: "Home" };
  const feed = { id: "feed", label: "Feed" };
  const bar = render("BottomTabBar", {
    id: "bar", activeId: home.id, items: [home, feed], onChange: (id: string) => changes.push(id),
  });
  const targetNodeId = bar.node("bar-feed").id;
  bar.click("bar-home");
  assert.deepEqual(changes, []);
  bar.update({ items: [{ ...feed, badge: 0 }, { ...home }] });
  assert.equal(bar.node("bar-feed").id, targetNodeId);
  assert.equal(bar.node("bar-feed").children[0].data, "Feed (0)");
  bar.dispatch("bar-feed", "click", { targetNodeId });
  bar.update({ activeId: feed.id });
  bar.click("bar-feed");
  assert.deepEqual(changes, ["feed"]);
});

for (const control of ["RadioGroup", "NativeSelect", "ToggleGroup"]) {
  test(control + " labels unnamed choices without changing their values", () => {
    const options = control === "ToggleGroup" ? "items" : "options";
    const empty = { value: "", label: "" };
    const second = { value: "Right", label: " " };
    const changes: string[] = [];
    const view = render(control, {
      id: "dir", [options]: [empty, second], onValueChange: (value: string) => changes.push(value),
    });
    const first = view.node("dir-");
    assert.equal(first.attrs.name, "Option 1 of 2");
    assert.equal(view.node("dir-Right").attrs.name, "Right");
    view.click("dir-");
    view.update({ [options]: [second, empty] });
    assert.equal(first.attrs.name, "Option 2 of 2");
    assert.equal(first.attrs.checked, true);
    view.click("dir-");
    assert.deepEqual(changes, [""]);
  });

  test(control + " reuses the radio for its value across option updates", () => {
    const options = control === "ToggleGroup" ? "items" : "options";
    const changes: string[] = [];
    const first = { value: "a", label: "First" };
    const second = { value: "b", label: "Second" };
    const view = render(control, {
      id: "layout", [options]: [first, second], onValueChange: (value: string) => changes.push(value),
    });
    const targetNodeId = view.node("layout-b").id;
    view.update({ [options]: [{ ...second, label: "New" }, { ...first, disabled: true }] });
    assert.equal(view.node("layout-b").id, targetNodeId);
    assert.equal(view.node("layout-b").attrs.name, "New");
    assert.equal(view.click("layout-a"), false);
    view.dispatch("layout-b", "click", { targetNodeId });
    assert.equal(view.node("layout-b").attrs.checked, true);
    view.click("layout-b");
    view.update({ [options]: [first, second], disabled: true });
    assert.equal(view.click("layout-a"), false);
    view.update({ disabled: false });
    view.click("layout-a");
    assert.deepEqual(changes, ["b", "a"]);
  });
}

test("InputOTP applies the current code point limit without owning the displayed value", () => {
  const changes: string[] = [];
  const otp = render("InputOTP", { id: "otp", value: "A", onChange: (v: string) => changes.push(v) });
  otp.dispatch("otp", "input", { value: "12345😀7" });
  for (const maxLength of [2, 0, -1]) {
    otp.update({ maxLength });
    otp.dispatch("otp", "input", { value: "A😀B" });
  }
  otp.dispatch("otp", "input", { value: "" });
  assert.deepEqual(changes, ["12345😀", "A😀", "", "", ""]);
  assert.equal(otp.node("otp").attrs.value, "A");
  otp.update({ value: "B" });
  assert.equal(otp.node("otp").attrs.value, "B");
});

test("InputOTP updates its hint with the same limit used for pasted code points", () => {
  const changes: string[] = [];
  const view = render("InputOTP", { id: "code", onChange: (value: string) => changes.push(value) });
  const input = view.node("code");
  assert.equal(input.attrs.placeholder, "000000");
  assert.equal(input.attrs.name, "One-time code");
  view.update({ maxLength: 4 });
  assert.equal(input.attrs.name, "One-time code");
  assert.equal(input.attrs.placeholder, "0000");
  view.dispatch("code", "input", { value: "A😀BCD" });
  view.update({ maxLength: 2.5, placeholder: "PIN", name: "Device code" });
  assert.equal(input.attrs.placeholder, "PIN");
  assert.equal(input.attrs.name, "Device code");
  view.update({ name: undefined });
  assert.equal(input.attrs.name, "PIN");
  view.update({ name: "  ", placeholder: " " });
  assert.equal(input.attrs.name, "One-time code");
  view.update({ name: undefined, placeholder: undefined });
  assert.equal(input.attrs.placeholder, "00");
  assert.equal(input.attrs.name, "One-time code");
  view.dispatch("code", "input", { value: "😀AB" });
  for (const maxLength of [0, -1, Number.MAX_SAFE_INTEGER]) {
    view.update({ maxLength, name: undefined });
    assert.equal(input.attrs.placeholder, "");
    assert.equal(input.attrs.name, "One-time code");
    view.dispatch("code", "input", { value: "1234567" });
  }
  assert.deepEqual(changes, ["A😀BC", "😀A", "", "", "1234567"]);
  assert.equal(input.attrs.value, "");
});

test("InputOTP exposes the input's focus, disabled state and accessible metadata", () => {
  const events: string[] = [];
  const otp = render("InputOTP", {
    id: "otp", value: "A", name: "Access code", description: "Six characters",
    autoFocus: true, tabIndex: 2, theme: "light",
    onFocus: () => events.push("focus"), onBlur: () => events.push("blur"),
    onChange: (v: string) => events.push(v),
  });
  const input = otp.node("otp");
  assert.equal(input.attrs.name, "Access code");
  assert.equal(input.attrs.description, "Six characters");
  assert.equal(input.attrs.autoFocus, true);
  assert.equal(input.attrs.tabIndex, 2);
  assert.equal(input.attrs.background, themes.light.input);
  otp.dispatch("otp", "focus");
  otp.dispatch("otp", "blur");
  otp.update({ disabled: true, focusable: false, name: "", description: undefined });
  assert.equal(input.attrs.disabled, true);
  assert.equal(input.attrs.focusable, false);
  assert.equal(input.attrs.name, "One-time code");
  assert.equal(input.attrs.placeholder, "000000");
  assert.equal(input.attrs.description, undefined);
  otp.dispatch("otp", "input", { value: "ignored" });
  otp.update({ disabled: false, focusable: true, placeholder: "Code", theme: "dark" });
  assert.equal(otp.node("otp"), input);
  assert.equal(input.attrs.name, "Code");
  assert.equal(input.attrs.background, themes.dark.input);
  otp.dispatch("otp", "input", { value: "1234567" });
  otp.dispatch("otp", "change", { value: "1234567" });
  assert.deepEqual(events, ["focus", "blur", "123456"]);
  assert.equal(input.attrs.value, "A");
});

test("SplitPane rejects requests past each limit without reversing direction", () => {
  const changes: number[] = [];
  const split = render("SplitPane", {
    id: "panes", ratio: 0.15, onRatioChange: (ratio: number) => changes.push(ratio),
  });
  const shrink = split.node("panes-shrink-btn");
  const grow = split.node("panes-grow-btn");
  split.click("panes-shrink-btn");
  assert.deepEqual(changes, []);
  assert.equal(shrink.attrs.disabled, true);
  assert.equal(shrink.attrs.name, "Shrink primary pane");
  assert.equal(grow.attrs.name, "Grow primary pane");
  assert.ok(shrink.attrs.minWidth >= 24 && grow.attrs.minHeight >= 24);
  split.click("panes-grow-btn");
  split.update({ ratio: 0.85 });
  split.click("panes-grow-btn");
  assert.equal(grow.attrs.disabled, true);
  split.click("panes-shrink-btn");
  assert.deepEqual(changes, [0.25, 0.75]);
  split.update({ ratio: 0.75 });
  split.click("panes-grow-btn");
  split.queueUpdate({ ratio: 0.8 });
  split.click("panes-grow-btn");
  assert.deepEqual(changes, [0.25, 0.75, 0.8]);
});

test("InputGroup follows the requested theme and defaults to a dark border", () => {
  const group = render("InputGroup", { id: "group", prefix: "@", suffix: ".ui" });
  const row = group.node("group");
  assert.equal(row.attrs.borderColor, themes.dark.border);
  group.update({ theme: "light" });
  assert.equal(row.attrs.borderColor, themes.light.border);
  group.update({ theme: undefined });
  assert.equal(row.attrs.borderColor, themes.dark.border);
});

for (const control of ["DropdownMenu", "ContextMenu"]) {
  test(control + " closes the original owner if a selection immediately replaces the menu", () => {
    const calls: string[] = [];
    const menu = render(control, {
      id: "menu", open: true, onOpenChange: (open: boolean) => calls.push("old " + open),
      items: [{ id: "pick", label: "First", onSelect() {
        calls.push("first");
        menu.update({
          onOpenChange: (open: boolean) => calls.push("new " + open),
          items: [{ id: "pick", label: "Second", onSelect: () => calls.push("second") }],
        });
      } }],
    });
    menu.click("pick");
    assert.deepEqual(calls, ["first", "old false"]);
    menu.click("pick");
    assert.deepEqual(calls, ["first", "old false", "second", "new false"]);
  });

  test(control + " exposes options only inside a listbox", () => {
    const events: (string | boolean)[] = [];
    const menu = render(control, {
      id: "menu", open: true, onOpenChange: (open: boolean) => events.push(open),
      items: [
        { id: "a", label: "A", onSelect: () => events.push("a") },
        { id: "b", label: "B", disabled: true, onSelect: () => events.push("b") },
      ],
    });
    assert.equal(menu.node("a").attrs.role, "menuitem");
    menu.update({ role: "listbox" });
    assert.equal(menu.node("menu").attrs.role, "listbox");
    assert.equal(menu.node("a").attrs.role, "option");
    assert.equal(menu.node("b").attrs.role, "option");
    menu.click("b");
    menu.click("a");
    assert.deepEqual(events, ["a", false]);
    menu.update({ role: "menu" });
    assert.equal(menu.node("a").attrs.role, "menuitem");
  });
}
