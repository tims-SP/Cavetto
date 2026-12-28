// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import { a, b, open } from "./foundation-images-scene.js";

export function checkImageLabels() {
  // A common directory or identical metadata must not make two buttons look the same.
  for (const same of [false, true]) {
    const stem = "Pictures/vacation/northern-route/2026-12-28/";
    const entry = (id: string) => ({ ...a, id, name: same ? a.name : stem + id + ".png" });
    const chosen = entry("b");
    const view = open();
    view.load([entry("a"), chosen, entry("c")], "a");
    view.search(same ? a.name : stem, 3);
    const second = view.pickName(1);
    const third = view.pickName(2);
    assert.notEqual(second, third);
    if (!same) assert.ok(second.includes("b.png") && third.includes("c.png"));
    assert.ok(Array.from(second).length <= 38);
    view.load([entry("a"), entry("c"), chosen], "a");
    assert.equal(view.pickName(2), second);
    assert.equal(view.pickName(1), third);
    view.search(chosen.name, same ? 3 : 1);
    view.click("image-pick-2", { action: "images_select", id: "b" });
    view.click("image-remove");
    if (same) assert.ok(view.rendered.some(batch => batch.includes("Remove edits and library copy of " + second)));
    view.click("image-remove-cancel");
    view.click("image-export", { action: "images_export", id: "b" });
  }

  // Persisted metadata may be empty or whitespace. Keep the same identity after reordering and filtering.
  {
    const first = { ...a, id: "a000000000000001", meta: "" };
    const second = { ...b, id: "b000000000000002", meta: " \t\u00a0 " };
    const third = { ...a, id: "c000000000000003", meta: " 120  bytes " };
    const selected = { ...a, id: "d000000000000004", name: "forest.png" };
    const view = open();
    view.load([second, first, third, selected], selected.id);
    assert.equal(view.pickName(0), "#2 · lake.png");
    assert.equal(view.pickName(1), "#1 · lake.png");
    assert.equal(view.pickName(2), "120  bytes · lake.png");
    view.load([first, second, third, selected], selected.id);
    assert.equal(view.pickName(0), "#1 · lake.png");
    assert.equal(view.pickName(1), "#2 · lake.png");
    view.search("winter", 1);
    assert.equal(view.pickName(1), "#2 · lake.png");
    view.click("image-pick-1", { action: "images_select", id: second.id });
    view.click("image-remove");
    assert.ok(view.rendered.some(batch => batch.includes("Remove edits and library copy of #2 · lake.png?")));
    view.click("image-remove-cancel");
  }
}

export function checkPagedLabels() {
  const paged = open();
  const names = [a, { ...a, id: "b" }, { ...a, id: "c", name: "#1 · 120 bytes · lake.png" },
    { ...a, id: "d", name: "forest.png" }, { ...a, id: "e" }];
  paged.load(names, "a");
  assert.equal(paged.pickName(3), "forest.png");
  assert.notEqual(paged.pickName(1), paged.pickName(2));
  paged.click("image-later");
  const lastLabel = paged.pickName(4);
  paged.click("image-earlier");
  assert.notEqual(paged.pickName(1), lastLabel);
  paged.search("#1", 1);
}
