import assert from "node:assert/strict";
import { render } from "./uikit_scene.mjs";

for (const component of ["Typography", "Label"]) {
  const { node, createElement, setProp } = render(component, {
    id: "copy", children: "Plan: 65%", selectable: true,
  });
  const label = node("copy");
  assert.equal(label.attrs.selectable, true);
  assert.throws(() => setProp(label, "selectable", "false"), /selectable must be a boolean/);
  assert.equal(label.attrs.selectable, true, "Rejected update replaced valid text selection");
  setProp(label, "selectable", false);
  assert.equal(label.attrs.selectable, false);
  for (const kind of ["button", "input", "textarea", "column", "switch"]) {
    const control = createElement(kind);
    assert.throws(() => setProp(control, "selectable", true), /requires a plain text element/);
    assert.equal(control.attrs?.selectable, undefined);
  }
  assert.equal(node("copy"), label, "Invalid props replaced a live node");
}
{
  let presses = 0;
  const { node, click } = render("Button", {
    id: "details", role: "link", onClick: () => ++presses, label: "Read",
  });
  assert.equal(node("details").attrs.role, "link");
  click("details");
  assert.equal(presses, 1);
}
console.log("UI_KIT_TEXT_AND_LINK_OK");

{
  const calls = [];
  const inspect = { id: "inspect", label: "Inspect", active: true };
  const measure = { id: "measure", label: "Measure", onSelect: () => calls.push("old") };
  const view = render("Toolbar", { id: "tools", items: [inspect, measure] });
  const target = view.node("measure");
  assert.equal(view.click("measure"), true);
  const current = { ...measure, label: "Ruler", active: true, onSelect: item => calls.push(item) };
  view.update({ items: [{ ...inspect, active: false }, current] });
  assert.equal(view.node("measure").id, target.id, "choosing the tool keeps its focus target");
  assert.equal(target.attrs.selected, true);
  assert.equal(target.children[0].data, "Ruler");
  assert.equal(view.node("inspect").attrs.selected, false);
  view.update({ items: [{ ...current, disabled: true }, inspect] });
  assert.equal(view.node("measure"), target);
  assert.equal(target.attrs.disabled, true);
  assert.equal(view.click("measure"), false);
  view.update({ items: [current, inspect] });
  assert.equal(view.click("measure"), true);
  assert.equal(calls.length, 2);
  assert.equal(calls[0], "old");
  assert.equal(calls[1], current);
}
{
  const a = { label: "First" };
  const b = { label: "Second" };
  const view = render("Toolbar", { id: "tools", items: [a, b] });
  const buttons = () => view.node("tools").children.filter(node => node.name === "button");
  const [first, second] = buttons();
  assert.equal(first.children[0].data, "First");
  assert.equal(second.children[0].data, "Second");
  view.update({ items: [b, a] });
  assert.equal(buttons()[0], second);
  assert.equal(buttons()[1], first);
}
// A host double-click delivers both targets before the next application tick.
for (const [change, expected] of [
  ["disabled", ["initial"]], ["removed", ["initial"]],
  ["rebound", ["initial", "new"]], ["same", ["initial", "initial"]],
]) {
  const calls = [];
  const initial = {
    id: "measure", label: "Measure",
    onSelect() {
      calls.push("initial");
      const next = { ...initial, disabled: change === "disabled" };
      if (change === "rebound") next.onSelect = () => calls.push("new");
      view.queueUpdate({ items: change === "removed" ? [] : [next] });
    },
  };
  const view = render("Toolbar", { id: "tools", items: [initial] });
  const target = view.node("measure");
  const event = { eventType: "click", publicId: "measure", targetNodeId: target.id, phase: "target" };
  assert.equal(view.dispatchEvents([{ ...event, sequence: 1 }, { ...event, sequence: 2 }]), true);
  assert.deepEqual(calls, expected, change);
  if (change === "removed") assert.equal(view.node("measure"), undefined);
  else {
    assert.equal(view.node("measure"), target);
    assert.equal(target.attrs.disabled, change === "disabled");
  }
  view.update({ items: [{ ...initial, onSelect: () => calls.push("fresh") }] });
  if (change === "removed") {
    assert.notEqual(view.node("measure").id, target.id);
    assert.equal(view.dispatchEvents([event]), false);
  }
  assert.equal(view.click("measure"), true);
  assert.deepEqual(calls, [...expected, "fresh"]);
  view.queueUpdate({ items: [{ ...initial, disabled: true }] });
  view.click("measure");
  assert.deepEqual(calls, [...expected, "fresh"], "pending disable also blocks a single click");
}
console.log("UI_KIT_TOOLBAR_IDENTITY_OK");

{
  const view = render("Tabs", { id: "tabs", items: [
    { value: "profile", label: "  " }, { value: "history" },
    { value: "", label: "" }, { value: "zero", label: 0 },
  ] });
  assert.equal(view.node("tabs-profile").attrs.name, "profile");
  assert.equal(view.node("tabs-history").attrs.name, "history");
  assert.equal(view.node("tabs-").attrs.name, "Option 3 of 4");
  assert.equal(view.node("tabs-zero").attrs.name, "0");
  view.update({ items: [{ value: "", label: "" }, { value: "history", label: " History " }] });
  assert.equal(view.node("tabs-").attrs.name, "Option 1 of 2");
  const tab = view.node("tabs-history");
  assert.equal(tab.attrs.name, " History ");
  view.update({ items: [{ value: "history", label: ["Visible", " rich"] }] });
  assert.equal(view.node("tabs-history"), tab);
  assert.equal(tab.attrs.name, undefined);
  assert.equal(tab.children.map(child => child.data).join(""), "Visible rich");
  view.update({ items: [{ value: "history", label: null }] });
  assert.equal(view.node("tabs-history"), tab);
  assert.equal(tab.attrs.name, "history");
}

{
  const first = { value: "a", label: 0 };
  const second = { value: "b", label: " 0 " };
  const third = { value: "c", name: "0", label: "Custom" };
  const literal = { value: "d", label: "0, 1 of 4" };
  const view = render("Tabs", { id: "group", items: [first, second, third, literal] });
  const tab = view.node("group-a");
  const names = (...keys) => keys.map(key => view.node("group-" + key).attrs.name);
  assert.deepEqual(names("a", "b", "c", "d"), ["Option 0, 1 of 4", "0, 2 of 4", "0, 3 of 4", "0, 1 of 4"]);
  view.update({ items: [second, first] });
  assert.equal(view.node("group-a"), tab);
  assert.equal(tab.attrs.selected, true);
  assert.deepEqual(names("b", "a"), ["0, 1 of 2", "0, 2 of 2"]);
  view.update({ items: [second] });
  assert.deepEqual(names("b"), [" 0 "]);
}

// A host double-click targets the same visible node twice before the next tick.
function doubleClick(view, publicId) {
  const targetNodeId = view.node(publicId).id;
  const event = { eventType: "click", phase: "target", publicId, targetNodeId };
  assert(view.dispatchEvents([{ ...event, sequence: 1 }, { ...event, sequence: 2 }]));
}
for (const change of ["disabled", "loading", "clear", "rebind", "retain"]) {
  const calls = [];
  const view = render("Button", {
    id: "save", label: "Save", onClick() {
      calls.push("save");
      if (change === "clear") view.queueUpdate({ onClick: undefined });
      if (change === "rebind") view.queueUpdate({ onClick: () => calls.push("new") });
      if (change === "disabled" || change === "loading") view.queueUpdate({ [change]: true });
    },
  });
  doubleClick(view, "save");
  const expected = change === "retain" ? ["save", "save"] : change === "rebind" ? ["save", "new"] : ["save"];
  assert.deepEqual(calls, expected, change);
}
{
  const calls = [];
  const view = render("Button", {
    id: "save", label: "Save", onClick: () => calls.push("save"),
    onFocus: () => view.queueUpdate({ disabled: true }),
  });
  const event = { phase: "target", publicId: "save", targetNodeId: view.node("save").id };
  view.dispatchEvents([{ ...event, eventType: "focus", sequence: 1 }, { ...event, eventType: "click", sequence: 2 }]);
  assert.deepEqual(calls, []);
  view.update({ disabled: false });
  view.click("save");
  assert.deepEqual(calls, ["save"]);
}
// A focus or the first click can replace a public target without unmounting its numeric node.
for (const first of ["focus", "click"]) {
  for (const change of ["id", "remove", "disabled", "hidden", "rebind"]) {
    for (const second of ["click", "contextmenu"]) {
      const calls = [];
      const update = () => {
        if (change === "hidden") view.setProp(button.parent, "hidden", true);
        view.queueUpdate({
          id: change === "id" ? "delete" : change === "remove" ? undefined : "save",
          disabled: change === "disabled",
          onClick: () => calls.push("new"),
          onContextMenu: ev => calls.push(ev.type),
        });
      };
      const view = render("Button", {
        id: "save", label: "Save", onFocus: update,
        onClick() { calls.push("save"); update(); }, onContextMenu() { calls.push("old"); },
      });
      const button = view.node("save");
      const event = { phase: "target", public_id: "save", target_node_id: button.id };
      view.dispatchEvents([{ ...event, event_type: first, sequence: 1 }, { ...event, event_type: second, sequence: 2 }]);
      const expected = first === "click" ? ["save"] : [];
      if (change === "rebind") expected.push(second === "click" ? "new" : "contextmenu");
      assert.deepEqual(calls, expected, [first, change, second].join(" "));
    }
  }
}

// An anonymous button may acquire a public identity while handling focus.
// The old press must not invoke that new action, even through a child label.
for (const identity of ["id", "testId", undefined]) {
  for (const phase of ["target", "bubble"]) {
    for (const type of ["click", "contextmenu"]) {
      const calls = [];
      const current = ev => calls.push(ev.type);
      const view = render("Button", {
        id: "before", onClick: () => calls.push("old"), onContextMenu: () => calls.push("old"),
        onFocus: () => view.queueUpdate({
          ...(identity ? { [identity]: "next" } : {}), onClick: current, onContextMenu: current,
        }),
      });
      const button = view.node("before");
      const label = view.createElement("label");
      view.setProp(label, "id", "label");
      view.update({ id: undefined, children: label });
      assert.equal(view.node("label").parent, button);
      const focus = { target_node_id: button.id, public_id: null, event_type: "focus", phase: "target" };
      const press = { ...focus, event_type: type, phase, origin_node_id: phase === "bubble" ? label.id : null };
      view.dispatchEvents([focus, press]);
      assert.deepEqual(calls, identity ? [] : [type], [identity, phase, type].join(" "));
      assert(view.dispatchEvents({ ...press, public_id: identity ? "next" : null }));
      assert.deepEqual(calls, identity ? [type] : [type, type]);
    }
  }
}

for (const component of ["Checkbox", "Switch"]) {
  const changes = [];
  const onCheckedChange = checked => changes.push(checked);
  const view = render(component, { id: "flag", label: "Pin", onCheckedChange });
  const flag = view.node("flag");
  assert.equal(flag.attrs.checked, false);
  view.click("flag");
  assert.equal(flag.attrs.checked, true);
  view.click("flag");
  assert.deepEqual(changes, [true, false], component);
  assert.equal(flag.attrs.checked, false);
  view.dispatch("flag", "change", { checked: true });
  view.dispatch("flag", "change", { checked: true });
  assert.equal(flag.attrs.checked, true);
  assert.deepEqual(changes, [true, false, true]);
  view.update({ disabled: true });
  view.dispatch("flag", "change", { checked: false });
  view.click("flag");
  assert.equal(flag.attrs.checked, true);
  assert.deepEqual(changes, [true, false, true]);
  view.update({ disabled: false, checked: false, onCheckedChange: undefined });
  assert.equal(flag.attrs.disabled, true);
  view.update({ onCheckedChange });
  assert.equal(flag.attrs.disabled, false);
  view.click("flag");
  assert.equal(flag.attrs.checked, false, "the parent still owns the value");
  assert.deepEqual(changes, [true, false, true, true]);
  view.update({ checked: true });
  assert.equal(view.node("flag"), flag);
  assert.equal(flag.attrs.checked, true);
}
{
  const calls = [];
  const items = [{ value: "a", label: "Alpha" }, { value: "b", label: "Beta" }];
  const view = render("Tabs", { id: "tabs", value: "a", items });
  const other = view.node("tabs-b");
  assert.equal(other.attrs.disabled, true);
  view.click("tabs-b");
  assert.equal(view.node("tabs-a").attrs.selected, true);
  view.update({ onValueChange: value => calls.push(value) });
  assert.equal(other.attrs.disabled, false);
  view.click("tabs-b");
  assert.deepEqual(calls, ["b"]);
  assert.equal(other.attrs.selected, false);
  view.update({ value: undefined, onValueChange: undefined });
  view.click("tabs-b");
  assert.equal(other.attrs.selected, true);
}
for (const component of ["Checkbox", "Switch", "Toggle"]) {
  const toggle = component === "Toggle";
  for (const disable of [false, true]) {
    const calls = [];
    const view = render(component, {
      id: "pinned",
      [toggle ? "onPressedChange" : "onCheckedChange"](value) {
        calls.push(value);
        if (disable) view.queueUpdate({ disabled: true });
      },
    });
    doubleClick(view, "pinned");
    assert.deepEqual(calls, disable ? [true] : [true, false], component);
    assert.equal(view.node("pinned").attrs[toggle ? "selected" : "checked"], disable);
  }
}
for (const component of ["RadioGroup", "NativeSelect", "ToggleGroup"]) {
  const calls = [];
  const view = render(component, {
    id: "size", [component === "ToggleGroup" ? "items" : "options"]: [{ value: "m", label: "Medium" }],
    onValueChange: value => calls.push(value),
  });
  doubleClick(view, "size-m");
  assert.deepEqual(calls, ["m"], component);
  assert.equal(view.node("size-m").attrs.checked, true);
}
for (const change of ["local", "accept", "disable", "remove", "retain"]) {
  const a = { value: "a", label: "Alpha" }, b = { value: "b", label: "Beta" };
  const calls = [];
  const view = render("Tabs", {
    id: "tabs", items: [a, b], value: change === "local" ? undefined : "a",
    onValueChange(value) {
      calls.push(value);
      if (change === "accept") view.queueUpdate({ value });
      if (change === "disable") view.queueUpdate({ items: [a, { ...b, disabled: true }] });
      if (change === "remove") view.queueUpdate({ items: [a] });
      if (change === "retain") view.queueUpdate({ items: [b, a] });
    },
  });
  const target = view.node("tabs-b");
  doubleClick(view, "tabs-b");
  // A parent retaining A still gets both requests on the live, reordered B.
  assert.deepEqual(calls, change === "retain" ? ["b", "b"] : ["b"], change);
  if (change === "remove") assert.equal(view.node("tabs-b"), undefined);
  else {
    assert.equal(view.node("tabs-b"), target);
    assert.equal(target.attrs.disabled, change === "disable");
    assert.equal(target.attrs.selected, change === "local" || change === "accept");
  }
}
for (const component of ["RadioGroup", "NativeSelect", "ToggleGroup"]) {
  const options = [{ value: "a", label: "One" }, { value: "b", label: "Two" }];
  const view = render(component, {
    id: "group", [component === "ToggleGroup" ? "items" : "options"]: options, value: "a",
  });
  const choice = view.node("group-b");
  assert.equal(choice.attrs.disabled, true, component);
  const calls = [];
  view.update({ onValueChange: value => calls.push(value) });
  assert.equal(choice.attrs.disabled, false);
  view.click("group-b");
  assert.deepEqual(calls, ["b"]);
  assert.equal(choice.attrs.checked, false, "the controlled selection belongs to the parent");
  view.update({ value: "b", onValueChange: undefined });
  assert.equal(choice.attrs.checked, true);
  assert.equal(view.node("group-a").attrs.disabled, true);
  view.update({ value: undefined });
  view.click("group-a");
  assert.equal(view.node("group-a").attrs.checked, true, "uncontrolled choices still work locally");
}

{
  const view = render("Toggle", { id: "pin", children: "Pinned" });
  const pin = view.node("pin");
  assert.equal(pin.attrs.name, "Pinned");
  view.update({ name: "Toggle pin", children: "Unpin" });
  assert.equal(pin.attrs.name, "Toggle pin");
  view.update({ name: " ", children: 0 });
  assert.equal(pin.attrs.name, "0");
  view.update({ label: "Pin" });
  assert.equal(pin.attrs.name, undefined);
  assert.equal(pin.attrs.label, "Pin");
}

{
  const view = render("Toggle", { id: "pin", pressed: false });
  const pin = view.node("pin");
  assert.equal(pin.attrs.disabled, true);
  const calls = [];
  view.update({ onPressedChange: pressed => calls.push(pressed) });
  view.click("pin");
  assert.deepEqual(calls, [true]);
  assert.equal(pin.attrs.selected, false);
  view.update({ pressed: true, onPressedChange: undefined });
  assert.equal(pin.attrs.disabled, true);
  assert.equal(pin.attrs.selected, true);
  view.update({ pressed: undefined });
  view.click("pin");
  assert.equal(pin.attrs.selected, true);
}

{
  const options = [{ value: "a", label: "Alpha" }, { value: "b", label: "Beta" }];
  const chosen = [];
  const combo = render("Combobox", { id: "filter", name: "Environment", options,
    onValueChange: next => chosen.push(next) });
  const trigger = combo.node("filter-select-trigger");
  const input = combo.node("filter").children.find(n => n.attrs?.role === "textbox");
  const search = (value, inputEpoch) =>
    combo.dispatchEvents({targetNodeId: input.id, eventType: "input", value, inputEpoch});
  combo.click("filter-select-trigger");
  combo.click("filter-select-option-a");
  assert.equal(trigger.attrs.description, "Alpha");
  search("bet", 1);
  assert.equal(trigger.attrs.description, "Alpha");
  combo.click("filter-select-trigger");
  assert.equal(combo.node("filter-select-option-a"), undefined);
  assert.ok(combo.node("filter-select-option-b"));
  search("missing", 2);
  assert.equal(trigger.attrs.disabled, true);
  assert.equal(trigger.attrs.description, "Alpha");
  assert.deepEqual(chosen, ["a"]);
  combo.update({ options: options.slice(1), placeholder: "Pick" });
  assert.equal(trigger.attrs.description, "Pick");
}

{
  const options = [{ value: "a", label: "Alpha" }, { value: "b", label: "Beta" }];
  const view = render("Select", { id: "env", name: "Environment", value: "a", options });
  const trigger = view.node("env-trigger");
  assert.equal(trigger.attrs.name, "Environment");
  assert.equal(trigger.attrs.description, "Alpha");
  assert.equal(trigger.attrs.disabled, true);
  const calls = [];
  view.update({ onChange: value => calls.push(value) });
  view.click("env-trigger");
  view.click("env-option-b");
  assert.deepEqual(calls, ["b"]);
  assert.equal(trigger.attrs.description, "Alpha");
  view.update({ value: "b" });
  assert.equal(trigger.attrs.description, "Beta");
  view.click("env-trigger");
  view.update({ onChange: undefined });
  assert.equal(trigger.attrs.expanded, false);
  assert.equal(trigger.attrs.disabled, true);
  view.update({ name: undefined, onValueChange: value => calls.push(value) });
  assert.equal(trigger.attrs.name, "Beta");
  assert.equal(trigger.attrs.description, undefined);
  assert.equal(trigger.attrs.disabled, false);
}

for (const controlled of [false, true]) {
  const calls = [];
  const view = render("Select", {
    id: "pick", options: ["a", "b"], value: controlled ? "a" : undefined,
    onValueChange: value => calls.push(["value", value]),
    onChange: value => calls.push(["change", value]),
  });
  view.click("pick-trigger");
  doubleClick(view, "pick-option-b");
  assert.deepEqual(calls, [["value", "b"], ["change", "b"]]);
  assert.equal(view.node("pick-trigger").attrs.expanded, false);
  view.click("pick-trigger");
  assert.equal(view.node("pick-option-b").attrs.selected, !controlled);
  const option = view.node("pick-option-b");
  view.queueUpdate({ options: [{ value: "b", label: "Beta", disabled: true }, "a"] });
  view.click("pick-option-b");
  assert.equal(view.node("pick-option-b"), option);
  assert.equal(option.attrs.disabled, true);
  assert.equal(option.attrs.name, "Beta");
  assert.equal(calls.length, 2, "a disabled row cannot commit after a reorder");
  view.update({ options: ["a", "b"] });
  view.queueUpdate({ options: ["a"] });
  view.click("pick-option-b");
  assert.equal(calls.length, 2, "the removed option cannot close the menu or commit");
  view.click("pick-option-a");
  assert.deepEqual(calls.slice(2), [["value", "a"], ["change", "a"]]);
}
for (const change of ["accept", "remove", "retain", "reorder"]) {
  const a = { id: "a", label: "Alpha" }, b = { id: "b", label: "Beta" };
  const calls = [];
  const view = render("BottomTabBar", {
    id: "bar", items: [a, b], activeId: "a",
    onChange(id) {
      calls.push(id);
      if (change === "accept") view.queueUpdate({ activeId: id });
      if (change === "remove") view.queueUpdate({ items: [a] });
      if (change === "reorder") view.queueUpdate({ items: [b, a] });
    },
  });
  doubleClick(view, "bar-b");
  assert.deepEqual(calls, change === "accept" || change === "remove" ? ["b"] : ["b", "b"], change);
}

for (const change of ["remove", "leaf", "select", "expand"]) {
  const calls = [];
  const root = { id: "r", label: "Root" };
  function notify(id) {
    calls.push(id);
    if (change === "expand") view.queueUpdate({ expandedIds: calls.length === 1 ? [id] : [] });
    else view.queueUpdate({ items: change === "leaf" ? [root] : [] });
  }
  const view = render("TreeView", {
    id: "tree", items: [{ ...root, children: [{ id: "child", label: "Child" }] }],
    onToggle: notify, onSelect: notify,
  });
  doubleClick(view, change === "select" ? "tree-item-r" : "tree-toggle-r");
  assert.deepEqual(calls, change === "expand" ? ["r", "r"] : ["r"], change);
}

for (const change of ["remove", "disable", "clear", "replace", "rename", "retain"]) {
  const calls = [];
  const column = { key: "name", header: "Name" };
  const view = render("DataTable", {
    id: "table", columns: [column],
    onSort(key) {
      calls.push(key);
      if (change === "remove") view.queueUpdate({ columns: [] });
      if (change === "disable") view.queueUpdate({ columns: [{ ...column, sortable: false }] });
      if (change === "clear") view.queueUpdate({ onSort: undefined });
      if (change === "replace") view.queueUpdate({ onSort: () => calls.push("replacement") });
      if (change === "rename") view.queueUpdate({ id: "other" });
    },
  });
  doubleClick(view, "table-sort-name");
  assert.deepEqual(calls, change === "retain" ? ["name", "name"] : ["name"], change);
  if (change === "replace") {
    view.click("table-sort-name");
    assert.deepEqual(calls, ["name", "replacement"]);
  }
}

for (const change of ["remove", "clear", "replace", "refresh", "reorder"]) {
  const calls = [];
  const a = { id: 0, name: "old" }, b = { id: "b", name: "peer" };
  const view = render("DataTable", {
    id: "table", columns: [{ key: "name", header: "Name" }], rows: [a, b],
    onRowSelect(key, row) {
      assert.equal(key, 0);
      calls.push(row.name);
      if (change === "remove") view.queueUpdate({ rows: [b] });
      if (change === "clear") view.queueUpdate({ onRowSelect: undefined });
      if (change === "replace") view.queueUpdate({ onRowSelect: () => calls.push("replacement") });
      if (change === "refresh") view.queueUpdate({ rows: [{ ...a, name: "new" }, b] });
      if (change === "reorder") view.queueUpdate({ rows: [b, a] });
    },
  });
  doubleClick(view, "table-row-0");
  const expected = change === "refresh" ? ["old", "new"] : change === "reorder" ? ["old", "old"] : ["old"];
  assert.deepEqual(calls, expected, change);
  if (change === "replace") {
    view.click("table-row-0");
    assert.deepEqual(calls, ["old", "replacement"]);
  }
}

{
  const view = render("DataTable", { id: "table", rows: [{ id: 1 }], height: 90, onRowSelect() {} });
  for (const height of [0, -1, 0.5, NaN, Infinity, Number.MAX_VALUE, 1, 25.5]) {
    view.update({ rowHeight: height });
    const expected = height === 1 || height === 25.5 ? height : 28;
    assert.equal(view.node("table-vlist").attrs.itemHeight, expected);
    assert.equal(view.node("table-row-1").attrs.height, expected);
    assert.equal(view.node("table-vlist").attrs.height, 90);
  }
}
// A close request can be accepted or ignored by the owner. A retained ID
// should invoke its current handler, even inside a single host batch.
for (const [change, expected] of [
  ["accept", ["first", false]], ["retain", ["first", false, "first", false]],
  ["replace", ["first", "new"]], ["remove", ["first"]], ["anonymous", ["first"]],
]) {
  const calls = [];
  const first = {
    id: change === "anonymous" ? undefined : "item", label: "First",
    closeOnSelect: change === "accept" || change === "retain",
    onSelect() {
      calls.push("first");
      if (change === "remove") view.queueUpdate({ actions: [] });
      if (change === "replace" || change === "anonymous") {
        view.queueUpdate({ actions: [{ ...first, label: "New", onSelect: () => calls.push("new") }] });
      }
    },
  };
  const view = render("ActionSheet", {
    id: "sheet", open: true, actions: [first],
    onOpenChange(open) {
      calls.push(open);
      if (change === "accept") view.queueUpdate({ open });
    },
  });
  doubleClick(view, first.id || "sheet-action-0");
  assert.deepEqual(calls, expected, change);
}
{
  const calls = [];
  const first = { label: "First", onSelect: () => calls.push("first") };
  const next = { label: "Next", onSelect: () => calls.push("next") };
  const view = render("ActionSheet", {
    id: "sheet", open: true, actions: [first, next], onOpenChange: value => calls.push(value),
  });
  const original = view.node("sheet-action-0");
  view.queueUpdate({ actions: [next, first] });
  view.dispatchEvents({ eventType: "click", publicId: "sheet-action-0", targetNodeId: original.id });
  assert.equal(view.node("sheet-action-1"), original);
  assert.deepEqual(calls, [], "a moved action cannot run or request close for its old ID");
  view.click("sheet-action-0");
  view.click("sheet-action-1");
  assert.deepEqual(calls, ["next", false, "first", false]);
}
for (const [component, id] of [["ActionSheet", "sheet-cancel"], ["BottomSheet", "sheet-close"]]) {
  const calls = [];
  const view = render(component, {
    id: "sheet", open: true, onOpenChange(open) { calls.push(open); view.queueUpdate({ open }); },
  });
  doubleClick(view, id);
  assert.deepEqual(calls, [false]);
  assert.equal(view.node("sheet"), undefined);
  view.update({ open: true });
  view.click(id);
  assert.deepEqual(calls, [false, false]);
}
for (const [component, slots] of [
  ["Field", ["label", "description", "error"]], ["InputGroup", ["prefix", "suffix"]], ["Questionnaire", ["title"]],
]) {
  const values = value => Object.fromEntries(slots.map(slot => [slot, value]));
  const view = render(component, { id: "form", ...values(0) });
  for (const value of [0, false, 1, 0]) {
    view.update(values(value));
    const labels = Array.from(view.node("form").children)
      .filter(node => node.name === "label").map(node => node.children[0].data);
    assert.deepEqual(labels, value === false ? [] : slots.map(() => String(value)), component);
  }
}
{
  const key = "x🎨".slice(0, 2);
  const calls = [];
  const view = render("DataTable", {
    id: "table", rows: [key, "x%uD83C", "x🎨", "x\uFFFD"].map(id => ({ id })),
    columns: [{ key, header: "Column" }],
    onRowSelect: id => calls.push(id), onSort: id => calls.push(id),
  });
  for (const suffix of ["sort-x%uD83C", "row-x%uD83C", "row-x%25uD83C", "row-x%F0%9F%8E%A8", "row-x%EF%BF%BD"]) {
    assert(view.click("table-" + suffix));
  }
  assert.deepEqual(calls, [key, key, "x%uD83C", "x🎨", "x\uFFFD"]);
}
// A previous callback can rebind a still-mounted listener in this host batch.
for (const [component, suffix, eventType, callback, detail, options] of [
  ["Input", "", "input", "onInput", { value: "笔记", inputEpoch: 1 }],
  ["Textarea", "", "change", "onChange", { text: "draft" }],
  ["InputOTP", "", "input", "onChange", { value: "123" }],
  ["Checkbox", "", "change", "onCheckedChange", { checked: true }],
  ["Switch", "", "click", "onCheckedChange", {}],
  ["Slider", "", "change", "onValueChange", { value: 70 }],
  ["Item", "", "click", "onClick", {}],
  ["TitleBar", "-min-btn", "click", "onMinimize", {}],
  ["TopBar", "-back", "click", "onBack", {}, { canGoBack: true }],
  ["SplitPane", "-grow-btn", "click", "onRatioChange", {}],
  ["Dialog", "", "dismiss", "onOpenChange", {}, { open: true }],
  ["Drawer", "-handle", "change", "onOpenChange", { value: 0 }, { open: true }],
  ["Command", "-input", "command", "onCancel", { key: "escape" }],
]) {
  let calls = 0;
  const view = render(component, { id: "before", ...options, [callback]: () => calls++ });
  const old = view.node("before" + suffix);
  view.queueUpdate({ id: "after" });
  view.dispatchEvents({ ...detail, targetNodeId: old.id, publicId: "before" + suffix, eventType });
  assert.equal(calls, 0, component + " ignored the previous binding");
  view.dispatch("after" + suffix, eventType, { ...detail, inputEpoch: 2 });
  assert.equal(calls, 1, component + " accepted the current binding");
}
for (const control of ["Input", "Textarea"]) {
  const calls = [];
  const view = render(control, { id: "edit", value: "kept",
    onInput: value => calls.push(["edit", value]), onChange: value => calls.push(["commit", value]) });
  view.dispatch("edit", "input", { text: "草稿", inputEpoch: 1 });
  view.dispatch("edit", "input", { value: "stale", inputEpoch: 1 });
  view.dispatch("edit", "input");
  view.dispatch("edit", "change");
  view.dispatch("edit", "change", { value: "", text: "fallback" });
  view.queueUpdate({ readOnly: true });
  view.dispatch("edit", "input", { value: "ignored", inputEpoch: 2 });
  assert.deepEqual(calls, [["edit", "草稿"], ["commit", ""]]);
  assert.equal(view.node("edit").attrs.value, "kept");
}
{
  const calls = [];
  const action = { id: "choose", label: "Choose", onSelect() {
    calls.push("pick");
    view.queueUpdate({ actions: [{ ...action, closeOnSelect: false }] });
  } };
  const view = render("ActionSheet", {
    id: "sheet", open: true, actions: [action], onOpenChange: open => calls.push(open),
  });
  view.click("choose");
  assert.deepEqual(calls, ["pick"], "the retained action withdrew dismissal");
}
for (const change of [{ id: "other" }, { open: false }, { actions: [] }]) {
  const calls = [];
  const view = render("ActionSheet", {
    id: "sheet", open: true, onOpenChange: () => calls.push("old"),
    actions: [{ id: "action", label: "Choose", onSelect() {
      calls.push("pick");
      view.queueUpdate({ ...change, onOpenChange: () => calls.push("new") });
    } }],
  });
  view.click("action");
  assert.deepEqual(calls, ["pick"], "a retired action cannot dismiss a different sheet");
}
{
  const calls = [];
  const view = render("ActionSheet", {
    id: "sheet", open: true, onOpenChange: () => calls.push("old"),
    actions: [{ id: "action", label: "Choose", onSelect() {
      calls.push("pick");
      if (calls.length === 1) view.queueUpdate({ onOpenChange: undefined });
    } }],
  });
  const action = view.node("action");
  view.click("action");
  assert.deepEqual(calls, ["pick"], "selection withdrew the close handler");
  view.update({ onOpenChange: open => calls.push(open) });
  assert.equal(view.node("action"), action);
  view.click("action");
  assert.deepEqual(calls, ["pick", "pick", false]);
}
console.log("UI_KIT_CHOICE_BATCH_OK");

{
  const calls = [];
  const a = { label: "Alpha", onSelect: () => calls.push("a") };
  const b = { label: "Beta", onSelect: () => calls.push("b") };
  const other = { label: "Alpha", onSelect: () => calls.push("other") };
  const view = render("Command", { id: "cmd", items: [a, a, b], autoFocus: true });
  const input = view.node("cmd-input");
  const rows = () => Array.from(view.node("cmd-list").children).filter(row => row.attrs?.role === "option");
  const selected = () => rows().filter(row => row.attrs.selected).map(row => row.id);
  const key = key => view.dispatch("cmd-input", "command", { key });
  const [first, second, beta] = rows();
  assert.notEqual(first.id, second.id);
  const names = () => rows().map(row => row.attrs.name);
  assert.deepEqual(names(), ["Alpha, 1 of 3", "Alpha, 2 of 3", "Beta"]);
  assert(rows().every(row => row.attrs.tabIndex === -1), "command results leave Tab navigation to the search field");
  assert.deepEqual(selected(), [first.id]);
  assert.equal(input.attrs.name, "Search commands");
  view.update({ placeholder: "  " });
  assert.equal(input.attrs.name, "Search commands");
  view.update({ placeholder: "Find a command" });
  assert.equal(input.attrs.name, "Find a command");
  view.update({ placeholder: undefined });
  assert.equal(input.attrs.description, "Alpha, 1 of 3");
  for (const [row, description] of [[second, "Alpha, 2 of 3"], [beta, "Beta, 3 of 3"], [first, "Alpha, 1 of 3"]]) {
    key("down");
    assert.deepEqual(selected(), [row.id]);
    assert.equal(input.attrs.description, description);
  }
  for (const row of [beta, second]) {
    key("up");
    assert.deepEqual(selected(), [row.id]);
  }
  key("enter");
  view.update({ items: [b, a, a, other] });
  assert.deepEqual(selected(), [second.id], "reordering keeps the active occurrence");
  assert.deepEqual(names(), ["Beta", "Alpha, 2 of 4", "Alpha, 3 of 4", "Alpha, 4 of 4"]);
  assert.equal(input.attrs.description, "Alpha, 3 of 4");
  key("down");
  assert.deepEqual(selected(), [rows()[3].id]);
  key("enter");
  key("down");
  view.update({ items: [other, b, a] });
  assert.deepEqual(selected(), [beta.id], "a unique object follows its new index");
  key("enter");
  assert(view.dispatchEvents({ targetNodeId: rows()[2].id, eventType: "click", phase: "target" }));
  assert.deepEqual(selected(), [rows()[2].id], "click moves the active occurrence");
  assert.equal(input.attrs.description, "Alpha, 3 of 3");
  key("enter");
  assert.deepEqual(calls, ["a", "other", "b", "a", "a"]);
  view.dispatch("cmd-input", "input", { value: "alpha" });
  assert.deepEqual(selected(), [rows()[0].id]);
  assert.equal(input.attrs.description, "Alpha, 1 of 2");
  assert.deepEqual(names(), ["Alpha, 1 of 2", "Alpha, 2 of 2"]);
  view.dispatch("cmd-input", "input", { value: "missing" });
  assert.deepEqual(selected(), []);
  assert.equal(input.attrs.description, "No commands found");
  key("enter");
  key("escape");
  assert.deepEqual(selected(), [rows()[0].id]);
  assert.equal(view.node("cmd-input"), input);
  assert.equal(input.attrs.value, "");
  assert.equal(input.attrs.name, "Search commands");
  assert.equal(input.attrs.description, "Alpha, 1 of 3");
  view.queueUpdate({ items: [] });
  key("enter");
  assert.deepEqual(selected(), []);
  assert.deepEqual(calls, ["a", "other", "b", "a", "a"]);
}
{
  const blank = { label: "" }, spaces = { label: "  " }, other = { label: "Two words" };
  const view = render("Command", { id: "cmd", items: [blank, spaces, other] });
  const input = view.node("cmd-input");
  const options = () => view.node("cmd-list").children.filter(row => row.attrs?.role === "option");
  const [first, second] = options();
  assert.equal(first.attrs.name, "1 of 3");
  view.dispatch("cmd-input", "command", { key: "down" });
  assert.equal(second.attrs.name, "2 of 3");
  assert.equal(input.attrs.description, second.attrs.name);
  view.update({ items: [spaces, other, blank] });
  assert.equal(second.attrs.name, "1 of 3");
  assert.equal(input.attrs.description, second.attrs.name);
  view.dispatch("cmd-input", "input", { value: " " });
  assert.equal(options()[0].attrs.name, "1 of 2");
  assert.equal(options()[1].attrs.name, "Two words");
}
// The first activation of a host double-click can remove just this occurrence.
for (const change of ["remove", "reorder", "retain"]) {
  let calls = 0;
  const b = { label: "Beta" };
  const a = {
    label: "Alpha",
    onSelect() {
      calls++;
      if (calls === 1) {
        const items = change === "remove" ? [a, b] : change === "reorder" ? [b, a, a] : [a, a, b];
        view.queueUpdate({ items });
      }
    },
  };
  const view = render("Command", { id: "cmd", items: [a, a, b] });
  const options = () => view.node("cmd-list").children.filter(row => row.attrs?.role === "option");
  const second = options()[1];
  const click = { targetNodeId: second.id, eventType: "click", phase: "target" };
  assert(view.dispatchEvents([{ ...click, sequence: 1 }, { ...click, sequence: 2 }]));
  assert.equal(options().includes(second), change !== "remove");
  assert.equal(calls, change === "remove" ? 1 : 2);
}
{
  const calls = [];
  const view = render("Command", { id: "old", items: [
    { label: "Alpha", onSelect: () => calls.push("A") },
    { label: "Beta", onSelect: () => calls.push("B") },
  ] });
  view.queueUpdate({ id: "search" });
  view.dispatch("old-input", "input", { value: "beta" });
  view.dispatch("search-input", "command", { key: "enter" });
  view.dispatch("search-input", "input", { text: "beta" });
  view.dispatch("search-input", "input");
  view.dispatch("search-input", "command", { key: "enter" });
  assert.deepEqual(calls, ["A", "B"]);
}
{
  const calls = [];
  const locked = { label: "Locked", disabled: true, onSelect: () => calls.push("locked") };
  const a = { label: "Alpha", onSelect: () => calls.push("a") };
  const b = { label: "Beta", onSelect: () => calls.push("b") };
  const view = render("Command", { id: "cmd", items: [locked, a, locked, b, locked] });
  const input = view.node("cmd-input");
  const options = () => Array.from(view.node("cmd-list").children).filter(row => row.attrs?.role === "option");
  const key = key => view.dispatch("cmd-input", "command", { key });
  const check = (description, selected) => {
    assert.equal(input.attrs.description, description);
    assert.deepEqual(options().filter(row => row.attrs.selected), selected ? [selected] : []);
  };
  const [first, alpha, , beta] = options();
  assert.equal(first.attrs.disabled, true);
  view.dispatchEvents({ targetNodeId: first.id, eventType: "click", phase: "target" });
  check("Alpha, 2 of 5", alpha);
  key("enter");
  key("up");
  check("Beta, 4 of 5", beta);
  key("enter");
  key("down");
  check("Alpha, 2 of 5", alpha);
  a.disabled = true;
  view.queueUpdate({ items: [locked, a, locked, b, locked] });
  key("enter");
  check("Beta, 4 of 5", beta);
  assert.equal(alpha.attrs.disabled, true);
  view.dispatch("cmd-input", "input", { value: "locked" });
  for (const action of ["up", "down", "enter"]) key(action);
  check("No enabled commands");
  key("escape");
  check("Beta, 4 of 5", options()[3]);
  // A command can disable itself before the next render in a host batch.
  b.onSelect = () => { calls.push("once"); b.disabled = true; };
  const enter = { publicId: "cmd-input", eventType: "command", key: "enter" };
  const staleClick = { targetNodeId: options()[3].id, eventType: "click", phase: "target" };
  view.dispatchEvents([{ ...enter, sequence: 1 }, { ...enter, sequence: 2 }, { ...staleClick, sequence: 3 }]);
  assert.deepEqual(calls, ["a", "b", "b", "once"]);
}
{
  const calls = [];
  const a = { label: "Alpha", onSelect: () => calls.push("a") };
  const b = { label: "Beta", onSelect: () => calls.push("b") };
  const view = render("Command", { id: "cmd", items: [a, b] });
  const key = key => view.dispatch("cmd-input", "command", { key });
  key("down");
  assert.equal(view.node("cmd-input").attrs.description, "Beta, 2 of 2");
  const input = view.node("cmd-input");
  const options = () => view.node("cmd-list").children.filter(row => row.attrs?.role === "option");
  const beta = options()[1];
  b.label = "A longer command";
  view.update({ items: [a, b] });
  assert.equal(options()[1], beta);
  assert.equal(beta.children[0].data, b.label);
  assert.equal(beta.attrs.name, b.label);
  assert.equal(input.attrs.description, "A longer command, 2 of 2");
  b.label = "  ";
  view.update({ items: [b, a] });
  assert.equal(options()[0], beta);
  assert.equal(beta.attrs.name, "1 of 2");
  assert.equal(input.attrs.description, "1 of 2");
  b.label = "Beta";
  b.disabled = true;
  view.update({ items: [a, b] });
  assert.equal(view.node("cmd-input"), input);
  assert.equal(beta.attrs.disabled, true);
  assert.equal(beta.attrs.name, "Beta");
  assert.equal(beta.children[0].data, "Beta");
  view.dispatchEvents({ targetNodeId: beta.id, eventType: "click", phase: "target" });
  assert.deepEqual(calls, []);
  assert.equal(view.node("cmd-input").attrs.description, "Alpha, 1 of 2");
  // A command which is enabled again cannot silently retake Enter.
  b.disabled = false;
  view.update({ items: [a, b] });
  assert.equal(view.node("cmd-input").attrs.description, "Alpha, 1 of 2");
  key("enter");
  key("down");
  key("enter");
  assert.deepEqual(calls, ["a", "b"]);
}
console.log("UI_KIT_COMMAND_OCCURRENCES_OK");

for (const options of [{}, { disabled: true }, { loading: true }, { onContextMenu: undefined }]) {
  const actions = [];
  const view = render("Button", {
    id: "actions", label: "Menu", onClick: () => actions.push("click"),
    onContextMenu: Object.freeze(ev => actions.push([ev.type, ev.point, ev.target.attrs.id])), ...options,
  });
  const enabled = !Object.keys(options).length;
  assert.equal(view.dispatch("actions", "contextmenu", { point: [25, 14] }), enabled);
  assert.deepEqual(actions, enabled ? [["contextmenu", [25, 14], "actions"]] : []);
  if (!options.disabled && !options.loading) {
    view.click("actions");
    assert.equal(actions.at(-1), "click");
  }
}
for (const component of ["DropdownMenu", "ContextMenu"]) {
  const calls = [];
  const item = { id: "pick", label: "Pick", onSelect: () => calls.push("pick") };
  const view = render(component, {
    id: "menu", open: true, items: [item],
    onOpenChange(open) { calls.push(open); view.queueUpdate({ open }); },
  });
  doubleClick(view, "pick");
  assert.deepEqual(calls, ["pick", false], component);
  assert.equal(view.node("menu"), undefined);
  // A controlled owner can reopen the menu and ignore subsequent close requests.
  view.update({ open: true, onOpenChange: open => calls.push(open) });
  view.click("pick");
  assert.deepEqual(calls, ["pick", false, "pick", false]);
  doubleClick(view, "pick");
  assert.deepEqual(calls.slice(4), ["pick", false, "pick", false]);
}
// The same public action ID can be reused by a different open panel.
// Only a refresh of the original owner may receive the second activation.
for (const component of ["DropdownMenu", "ContextMenu"]) {
  for (const change of [{ id: "other" }, { open: false }, { onOpenChange: undefined }]) {
    const calls = [];
    const view = render(component, {
      id: "menu", open: true, onOpenChange: open => calls.push(open),
      items: [{ id: "pick", label: "Pick", onSelect() {
        calls.push("picked");
        view.queueUpdate(change);
      } }],
    });
    view.click("pick");
    assert.deepEqual(calls, ["picked"], component);
  }
}
for (const component of ["ActionSheet", "DropdownMenu", "ContextMenu"]) {
  const field = component === "ActionSheet" ? "actions" : "items";
  for (const [id, nextId] of [["old", "new"], ["old", undefined], [undefined, "new"], ["old", "old"], [undefined, undefined]]) {
    const calls = [];
    const first = {
      id: "choose", label: "First",
      onSelect() {
        calls.push("first");
        view.queueUpdate({
          id: nextId, [field]: [{ id: "choose", label: "Second", onSelect: () => calls.push("second") }],
          onOpenChange: () => calls.push("close-second"),
        });
      },
    };
    const view = render(component, {
      id, open: true, [field]: [first], onOpenChange: () => calls.push("close-first"),
    });
    doubleClick(view, "choose");
    const expected = ["first"];
    if (component !== "ActionSheet" || id === nextId) expected.push("close-first");
    if (id === nextId) expected.push("second", "close-second");
    assert.deepEqual(calls, expected, component + " " + id + " to " + nextId);
    calls.length = 0;
    view.click("choose");
    assert.deepEqual(calls, ["second", "close-second"], component);
  }
}
for (const change of ["remove", "disable", "replace"]) {
  const calls = [];
  const item = {
    id: "pick", label: "Pick",
    onSelect() {
      calls.push("pick");
      const next = { ...item, disabled: change === "disable", onSelect: () => calls.push("new") };
      view.queueUpdate({ items: change === "remove" ? [] : [next] });
    },
  };
  const view = render("DropdownMenu", { open: true, items: [item], onOpenChange: open => calls.push(open) });
  doubleClick(view, "pick");
  assert.deepEqual(calls, change === "replace" ? ["pick", false, "new", false] : ["pick", false], change);
}
console.log("UI_KIT_CONTEXT_MENU_OK");

for (const [component, padding] of [["Tooltip", 6], ["Popover", 12], ["HoverCard", 12]]) {
  const view = render(component, {
    id: "surface", open: true, anchorRef: "trigger", children: "Details", content: "Help",
  });
  const surface = view.node("surface");
  assert.equal(surface.attrs.anchorRef, "trigger");
  assert.equal(surface.children[0].attrs.padding, padding);
}
console.log("UI_KIT_OVERLAY_PADDING_OK");

for (const invalid of [-1, 0.2, Number.MAX_SAFE_INTEGER + 1]) {
  const view = render("Pagination", { id: "notes", totalPages: invalid });
  assert.equal(view.node("notes-status").children[0].data, "Invalid page");
  assert.equal(view.node("notes-prev").attrs.disabled, true);
  assert.equal(view.node("notes-next").attrs.disabled, true);
}

for (const kind of ["Pagination", "Carousel"]) {
  const page = kind === "Pagination";
  const controls = page ? { totalPages: 3 } : { items: ["first", "second", "third"] };
  const controlKey = page ? "page" : "index";
  const callback = page ? "onPageChange" : "onIndexChange";
  const first = page ? 1 : 0;
  const id = "notes";
  function check({ node }, value) {
    assert.equal(node("notes-prev").attrs.disabled, value === first);
    assert.equal(node("notes-next").attrs.disabled, value === first + 2);
    const displayed = node(page ? "notes-status" : "notes-content");
    const children = page ? displayed.children : displayed.children[0].children;
    const actual = children.map(child => child.data).join("");
    assert.equal(actual, page ? "Page " + value + " / 3" : controls.items[value]);
  }
  {
    const events = [];
    const view = render(kind, { id, ...controls, [callback]: value => events.push(value) });
    check(view, first);
    view.click("notes-prev");
    assert.deepEqual(events, []);
    view.click("notes-next");
    check(view, first + 1);
    view.click("notes-next");
    check(view, first + 2);
    view.click("notes-next");
    view.click("notes-prev");
    check(view, first + 1);
    assert.deepEqual(events, [first + 1, first + 2, first + 1]);
  }
  {
    const events = [];
    const view = render(kind, {
      id, ...controls, [controlKey]: first + 1, [callback]: value => events.push(value),
    });
    view.click("notes-prev");
    check(view, first + 1);
    assert.deepEqual(events, [first]);
  }
  {
    const view = render(kind, { id, ...controls, [page ? "defaultPage" : "defaultIndex"]: first + 1 });
    check(view, first + 1);
    view.click("notes-prev");
    check(view, first);
  }
  {
    const value = page ? 0 : -1;
    check(render(kind, { id, ...controls, [controlKey]: value, [callback]() {} }), first);
    check(render(kind, { id, ...controls, [controlKey]: 100, [callback]() {} }), first + 2);
    const invalid = render(kind, { id, ...controls, [controlKey]: NaN });
    const display = invalid.node(page ? "notes-status" : "notes-content");
    assert.equal(page ? display.children[0].data : display.children[0].children[0].children[0].data,
      page ? "Invalid page" : "Invalid slide");
  }
  {
    const calls = [];
    const view = render(kind, {
      id, ...controls, [controlKey]: first + 1, [callback]: value => calls.push(["old", value]),
    });
    const next = view.node("notes-next");
    assert.equal(view.click("notes-next"), true);
    check(view, first + 1);
    view.update({ disabled: true, [callback]: value => calls.push(["current", value]) });
    for (const action of ["notes-prev", "notes-next"]) {
      assert.equal(view.node(action).attrs.disabled, true);
      assert.equal(view.click(action), false);
    }
    assert.deepEqual(calls, [["old", first + 2]]);
    view.update({ disabled: false, [controlKey]: first });
    check(view, first);
    assert.equal(view.node("notes-next"), next);
    assert.equal(view.click("notes-next"), true);
    assert.deepEqual(calls, [["old", first + 2], ["current", first + 1]]);
    check(view, first);
  }
  for (const settings of [
    page ? { totalPages: 0 } : { items: [] },
    { ...controls, disabled: true },
    { ...controls, [controlKey]: NaN },
    { ...controls, [controlKey]: Number.MAX_SAFE_INTEGER + 1 },
    { ...controls, [controlKey]: first + 1, [callback]: undefined },
  ]) {
    const events = [];
    const view = render(kind, { id, [callback]: value => events.push(value), ...settings });
    for (const action of ["notes-prev", "notes-next"]) {
      assert.equal(view.node(action).attrs.disabled, true);
      view.click(action);
    }
    assert.deepEqual(events, []);
  }
}
console.log("UI_KIT_PAGING_BOUNDARIES_OK");

function capturedDrag(view, id, phase, x = 0, extra = {}) {
  return view.dispatch(id, "drag", {
    pointerCapture: true,
    value: { gesture: "one", phase, delta: [x, 0], velocity: [0, 0], size: [160, 60], ...extra },
  });
}

{
  const events = [];
  const view = render("Carousel", {
    id: "slides", items: ["one", "two"], onIndexChange: index => events.push(index),
  });
  const id = "slides-content";
  const content = view.node(id);
  const transform = () => content.children[0].attrs?.transform2d;
  assert.equal(content.attrs.name, "Slide 1 / 2");
  assert.equal(content.attrs["data-drag-axis"], "horizontal");
  capturedDrag(view, id, "end", -80);
  capturedDrag(view, id, "start");
  capturedDrag(view, id, "move", 80);
  assert.equal(transform(), undefined);
  capturedDrag(view, id, "move", -80);
  assert.equal(transform().translateX, -80);
  assert.equal(content.attrs.name, "Slide 1 / 2");
  assert.deepEqual(events, []);
  capturedDrag(view, id, "cancel");
  capturedDrag(view, id, "end", -80);
  assert.equal(transform(), undefined);
  assert.deepEqual(events, []);

  capturedDrag(view, id, "start");
  capturedDrag(view, id, "end", -80, { gesture: "stale" });
  assert.deepEqual(events, []);
  capturedDrag(view, id, "end", -80);
  assert.equal(content.attrs.name, "Slide 2 / 2");
  capturedDrag(view, id, "start");
  capturedDrag(view, id, "move", 80);
  assert.equal(transform().translateX, 80);
  capturedDrag(view, id, "end", 80);
  assert.equal(content.attrs.name, "Slide 1 / 2");
  assert.deepEqual(events, [1, 0]);
}

{
  const actions = [];
  const view = render("Carousel", { id: "gallery", onIndexChange: index => actions.push(index) });
  function slide(label) {
    const button = view.createElement("button");
    view.setProp(button, "id", "slide-action");
    view.setProp(button, "onClick", () => actions.push(label));
    return button;
  }
  const old = slide("old");
  const content = "gallery-content";
  view.update({ items: [old, "second"] });
  assert.equal(view.click("slide-action"), true);
  capturedDrag(view, content, "start");
  capturedDrag(view, content, "move", -80);
  assert.equal(view.node(content).children[0].attrs.transform2d.translateX, -80);
  view.update({ disabled: true });
  assert.equal(view.node(content).children[0].attrs.transform2d, undefined);
  assert.equal(view.node("slide-action"), old);
  assert.equal(view.click("slide-action"), false, "disabled carousel must block actions inside the current slide");
  assert.equal(capturedDrag(view, content, "move", -100), false);
  assert.deepEqual(actions, ["old"]);
  const current = slide("current");
  view.update({ items: [current, "second"] });
  assert.equal(view.node("slide-action"), current);
  assert.equal(view.click("slide-action"), false);
  view.update({ disabled: false });
  assert.equal(capturedDrag(view, content, "end", -80), true);
  assert.equal(view.node("slide-action"), current, "a stale release cannot advance the new collection");
  assert.equal(view.dispatch("slide-action", "click", { targetNodeId: old.id }), false);
  assert.equal(view.click("slide-action"), true);
  assert.deepEqual(actions, ["old", "current"]);

  capturedDrag(view, content, "start", 0, { gesture: "fresh" });
  capturedDrag(view, content, "end", -80, { gesture: "fresh" });
  assert.equal(view.node("slide-action"), undefined);
  assert.deepEqual(actions, ["old", "current", 1]);
  view.update({ items: [current] });
  assert.equal(view.click("gallery-next"), false);
  assert.equal(view.click("slide-action"), true, "a single slide can still contain actions");
  assert.deepEqual(actions, ["old", "current", 1, "current"]);
}

for (const disabled of [false, true]) {
  const events = [];
  const view = render("Carousel", {
    id: "controlled-slides", items: ["one", "two"], index: 1, disabled,
    onIndexChange: index => events.push(index),
  });
  const id = "controlled-slides-content";
  assert.equal(view.node(id).attrs["data-drag-axis"], disabled ? undefined : "horizontal");
  capturedDrag(view, id, "start");
  capturedDrag(view, id, "end", 80);
  assert.deepEqual(events, disabled ? [] : [0]);
  assert.equal(view.node(id).attrs.name, "Slide 2 / 2", "Only the owner can change the controlled selection");
}

{
  let clicked = 0;
  const view = render("Button", { id: "ordinary", label: "Ordinary", onClick: () => ++clicked });
  assert.equal(capturedDrag(view, "ordinary", "start"), false);
  assert.equal(capturedDrag(view, "ordinary", "end", 80), false);
  view.click("ordinary");
  assert.equal(clicked, 1);
}
console.log("UI_KIT_CAROUSEL_DRAG_OK");

// Rune cancels a held primary drag before a replacement press. A delayed
// terminal sample must neither commit the old gesture nor clear the new one.
{
  const changes = [];
  const view = render("Carousel", {
    id: "photos", index: 0, items: ["first", "second"], onIndexChange: index => changes.push(index),
  });
  const id = "photos-content";
  const preview = () => view.node(id).children[0].attrs?.transform2d?.translateX;
  capturedDrag(view, id, "start");
  capturedDrag(view, id, "move", -70);
  assert.equal(preview(), -70);
  capturedDrag(view, id, "cancel");
  assert.equal(preview(), undefined);
  capturedDrag(view, id, "start", 0, { gesture: "two" });
  capturedDrag(view, id, "move", -40, { gesture: "two" });
  capturedDrag(view, id, "end", -90);
  assert.equal(preview(), -40);
  assert.deepEqual(changes, []);
  capturedDrag(view, id, "end", -40, { gesture: "two", velocity: [-650, 0] });
  assert.equal(preview(), undefined);
  assert.deepEqual(changes, [1]);
  assert.equal(view.node(id).attrs.name, "Slide 1 / 2");
}
console.log("UI_KIT_CAROUSEL_REPLACEMENT_OK");

// The host keeps keyboard focus by numeric node, even when the public ID is unchanged.
{
  const changes = [];
  const branch = { id: "src", label: "Source", children: [{ id: "file", label: "File" }] };
  const other = { id: "docs", label: "Docs" };
  const view = render("TreeView", {
    id: "files", items: [branch, other], expandedIds: [], selectedId: "docs",
    onToggle: id => changes.push(["toggle", id]), onSelect: id => changes.push(["select", id]),
  });
  const toggle = view.node("files-toggle-src");
  const parent = view.node("files-item-src");
  const sibling = view.node("files-item-docs");
  view.click("files-toggle-src");
  assert.deepEqual(changes, [["toggle", "src"]]);
  assert.equal(view.node("files-item-file"), undefined, "the owner controls expansion");
  view.update({ expandedIds: ["src"] });
  assert.equal(view.node("files-toggle-src").id, toggle.id);
  assert.equal(view.node("files-item-src").id, parent.id);
  assert.equal(view.node("files-item-docs").id, sibling.id);
  assert.equal(toggle.attrs.name, "Collapse Source");
  assert.equal(toggle.attrs.expanded, true);
  assert.equal(parent.attrs.role, "treeitem");
  assert.equal(parent.attrs.expanded, true);
  const child = view.node("files-item-file");
  assert.equal(child.attrs.expanded, undefined);
  assert.equal(view.node("files-toggle-file"), undefined);
  view.click("files-item-file");
  assert.deepEqual(changes, [["toggle", "src"], ["select", "file"]]);
  assert.equal(child.attrs.selected, false);
  assert.equal(sibling.attrs.selected, true);
  view.update({ selectedId: "file", items: [other, { ...branch, label: "Code" }] });
  assert.equal(child.attrs.selected, true);
  assert.equal(sibling.attrs.selected, false);
  assert.equal(toggle.attrs.name, "Collapse Code");
  assert.equal(parent.attrs.name, "Code");
  view.dispatch("files-toggle-src", "click", { targetNodeId: toggle.id });
  assert.deepEqual(changes.at(-1), ["toggle", "src"]);
  view.update({ expandedIds: [] });
  assert.equal(view.node("files-toggle-src").id, toggle.id);
  assert.equal(toggle.attrs.name, "Expand Code");
  assert.equal(toggle.attrs.expanded, false);
  assert.equal(parent.attrs.expanded, false);
  assert.equal(view.node("files-item-file"), undefined);
  view.update({ expandedIds: ["src"] });
  assert.equal(view.dispatch("files-item-file", "click", { targetNodeId: child.id }), false);
  assert.equal(view.node("files-item-file").attrs.selected, true);
  view.update({ items: [{ ...branch, children: [] }] });
  assert.equal(view.node("files-toggle-src"), undefined);
  assert.equal(view.node("files-item-src").id, parent.id);
  assert.equal(parent.attrs.expanded, undefined);
  assert.equal(changes.length, 3);
}
console.log("UI_KIT_TREE_VIEW_OK");
