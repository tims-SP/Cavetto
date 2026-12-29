// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import { a, b, open } from "./foundation-images-scene.js";

export function checkCollectionEdits() {
  // Membership changes preserve the provider selection. Editing the sole
  // remaining member selects it, even without an explicit Load preview.
  const edited = open();
  const member = { ...b, collections: ["Travel"] };
  const outside = { ...member, collections: [] };
  const rotated = { ...a, edits: { ...a.edits, rotation: 1 }, preview: "rotated-a" };
  edited.load([a, member], a.id);
  edited.click("image-pick-1", { action: "images_select", id: b.id });
  edited.load([a, member], b.id);
  edited.click("image-collections");
  edited.click("image-collection-list-pick-0");
  edited.click("image-collection-edit");
  edited.click("image-collection-remove-0", { action: "images_collection", id: b.id, collection: "Travel", member: false });
  edited.load([a, outside], b.id);
  edited.click("image-rotate", { action: "images_edit", id: a.id, edit: "rotate" });
  edited.load([rotated, outside], a.id);
  edited.expectPreview(rotated.preview);
  edited.click("image-collection-edit");
  edited.click("image-collection-remove-0", { action: "images_collection", id: a.id, collection: "Travel", member: false });
  edited.load([{ ...rotated, collections: [] }, outside], a.id);
  edited.click("image-export", { action: "images_export", id: a.id });
  edited.expectPreview(rotated.preview);
  edited.click("image-remove");
  edited.click("image-remove-confirm", { action: "images_remove", id: a.id });

  // A queued provider update can invalidate the editor or the membership
  // after hit testing. A mere metadata refresh still accepts the same action.
  for (const change of ["selection", "membership", "metadata"]) {
    const pending = open();
    pending.load([a, member], a.id);
    pending.click("image-collection-edit");
    const target = change === "selection" ? b.id : a.id;
    pending.queue([{ ...a, meta: "updated", collections: change === "membership" ? [] : a.collections }, member], target);
    pending.click("image-collection-remove-0", change === "metadata"
      ? { action: "images_collection", id: a.id, collection: "Travel", member: false } : null);
    pending.click("image-export", { action: "images_export", id: target });
  }

  {
    const pending = open();
    pending.load([a, member], a.id);
    pending.click("image-collection-edit");
    pending.input("image-collection-name", "Winter");
    pending.queue([a, member], b.id);
    pending.click("image-collection-add");
    pending.click("image-export", { action: "images_export", id: b.id });
  }

  // Web changes metadata without changing the provider's preview ID. The last
  // removal clears the filter, but must not revive the original image's pin.
  for (const action of ["collection", "tag"]) {
    const filtered = open();
    filtered.load([a, member], a.id);
    filtered.click("image-collections");
    filtered.click("image-collection-list-pick-0");
    filtered.click("image-collection-edit");
    const firstRemoval = filtered.node("image-collection-remove-0");
    filtered.click("image-collection-remove-0", {
      action: "images_collection", id: a.id, collection: "Travel", member: false,
    });
    filtered.load([{ ...a, collections: [] }, member], a.id);
    filtered.click("image-export", { action: "images_export", id: b.id });
    filtered.click("image-tags");
    filtered.input("image-tag-input", "River");
    const draft = filtered.node("image-tag-input");
    if (action === "collection") {
      filtered.click("image-collection-edit");
      filtered.click("image-collection-remove-0", null, firstRemoval);
      filtered.click("image-collection-remove-0", {
        action: "images_collection", id: b.id, collection: "Travel", member: false,
      });
      filtered.load([{ ...a, collections: [] }, outside], a.id);
    } else {
      filtered.click("image-tag", { action: "images_add_tag", id: b.id, tag: "picked" });
      filtered.load([a, { ...member, tags: ["picked"] }], a.id);
    }
    filtered.click("image-export", { action: "images_export", id: b.id });
    assert.equal(filtered.node("image-tag-input"), draft);
    filtered.click("image-tag-add", { action: "images_add_tag", id: b.id, tag: "River" });
    filtered.click("image-remove");
    filtered.click("image-remove-confirm", { action: "images_remove", id: b.id });
  }
}
