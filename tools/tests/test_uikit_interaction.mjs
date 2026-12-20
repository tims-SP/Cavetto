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
