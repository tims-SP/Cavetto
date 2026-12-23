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

{
  const events = [];
  const view = render("Carousel", {
    id: "slides", items: ["one", "two"], onIndexChange: index => events.push(index),
  });
  const content = view.node("slides-content");
  const snap = (value, phase = "target") => view.dispatch("slides-content", "carouselsnap", { value, phase });
  assert.equal(content.attrs.name, "Slide 1 / 2");
  assert.equal(content.attrs["data-carousel-prev"], false);
  assert.equal(content.attrs["data-carousel-next"], true);
  snap(-1);
  snap(2);
  snap("1");
  assert.deepEqual(events, []);
  snap(1, "bubble");
  assert.deepEqual(events, []);
  snap(1);
  assert.equal(content.attrs.name, "Slide 2 / 2");
  assert.equal(content.attrs["data-carousel-prev"], true);
  assert.equal(content.attrs["data-carousel-next"], false);
  snap(1);
  assert.deepEqual(events, [1]);
  snap(-1);
  assert.deepEqual(events, [1, 0]);
}

for (const disabled of [false, true]) {
  const events = [];
  const view = render("Carousel", {
    id: "controlled-slides", items: ["one", "two"], index: 1, disabled,
    onIndexChange: index => events.push(index),
  });
  const content = view.node("controlled-slides-content");
  view.dispatch("controlled-slides-content", "carouselsnap", { value: -1 });
  assert.deepEqual(events, disabled ? [] : [0]);
  assert.equal(content.attrs.name, "Slide 2 / 2", "Only the owner can change the controlled selection");
}
console.log("UI_KIT_CAROUSEL_SNAP_OK");
