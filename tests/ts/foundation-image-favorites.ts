// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import { a, b, open } from "./foundation-images-scene.js";

export function checkFavoriteSelection() {
  // Widening the list cancels removal even though B remains selected. After an
  // explicit pick of A, a late Favorites snapshot still names B and reorders both rows.
  const groups = open();
  const favorite = { ...b, favorite: true };
  groups.load([a, favorite], b.id);
  groups.click("image-favorites");
  groups.click("image-remove");
  const favoriteConfirm = groups.node("image-remove-confirm");
  groups.click("image-favorites");
  groups.click("image-remove-confirm", null, favoriteConfirm);
  groups.expectExport(b.id);
  groups.click("image-pick-0", { action: "images_select", id: a.id });
  groups.expectExport(a.id);
  groups.load([favorite, a], b.id);
  groups.click("image-remove");
  groups.click("image-remove-confirm", { action: "images_remove", id: a.id });

  // Narrowing away from A must still select B. Widening keeps B but renews
  // its sharing token, even while the provider still reports A.
  const sharing = open();
  sharing.load([a, favorite], a.id, 0);
  sharing.click("image-favorites", { action: "images_select", id: b.id, selectionGeneration: 1 });
  sharing.click("image-favorites", { action: "images_select", id: b.id, selectionGeneration: 2 });
  sharing.load([a, favorite], b.id, 2);
  sharing.click("image-share-board-2-token-b", { action: "images_share_item", selectionId: "token-b", selectionGeneration: 2 });

  // Narrowing the library must keep a displayed favorite even before its
  // selection reaches the provider. The tag draft belongs to that same image.
  const narrowed = open();
  const paired = [{...a, favorite: true, preview: "first"}, {...favorite, preview: "second"}];
  narrowed.load(paired, a.id);
  narrowed.click("image-pick-1", { action: "images_select", id: b.id });
  narrowed.click("image-tags");
  narrowed.input("image-tag-input", "River");
  narrowed.click("image-favorites", { action: "images_select", id: b.id });
  narrowed.expectPreview("second");
  narrowed.click("image-tag-add", { action: "images_add_tag", id: b.id, tag: "River" });
  narrowed.expectExport(b.id);
  narrowed.click("image-rotate", { action: "images_edit", id: b.id, edit: "rotate" });
  narrowed.click("image-remove");
  narrowed.click("image-remove-confirm", { action: "images_remove", id: b.id });
  // A removed pin cannot interrupt the next preview's unfinished edit.
  const returned = open();
  returned.load(paired, a.id);
  returned.click("image-pick-1", { action: "images_select", id: b.id });
  returned.click("image-remove");
  const previousPrompt = returned.node("image-remove-confirm");
  returned.load([paired[0]!], a.id);
  returned.click("image-tags");
  returned.input("image-tag-input", "River");
  const editor = returned.node("image-tag-input");
  returned.load([...paired].reverse(), a.id);
  returned.expectPreview("first");
  assert.equal(returned.node("image-tag-input"), editor);
  returned.click("image-remove-confirm", null, previousPrompt);
  returned.click("image-tag-add", { action: "images_add_tag", id: a.id, tag: "River" });
  returned.click("image-pick-0", { action: "images_select", id: b.id });
  returned.expectPreview("second");

  const confirmed = open();
  confirmed.load(paired, b.id);
  confirmed.click("image-remove");
  const retiredConfirm = confirmed.node("image-remove-confirm");
  confirmed.click("image-favorites");
  confirmed.click("image-remove-confirm", null, retiredConfirm);
  confirmed.expectPreview("second");
  confirmed.expectExport(b.id);

  // A fresh projection of the same image keeps its draft. Moving to another
  // image with the same filename must still retire that editor.
  confirmed.click("image-tags");
  confirmed.input("image-tag-input", "Lake");
  const favoriteEditor = confirmed.node("image-tag-input");
  confirmed.load(structuredClone(paired), b.id);
  confirmed.click("image-favorites");
  assert.equal(confirmed.node("image-tag-input"), favoriteEditor);
  confirmed.expectPreview("second");
  const addTag = confirmed.node("image-tag-add");
  confirmed.click("image-tag-add", { action: "images_add_tag", id: b.id, tag: "Lake" });
  confirmed.click("image-pick-0", { action: "images_select", id: a.id });
  confirmed.click("image-tag-add", null, addTag);
  confirmed.expectExport(a.id);
}
