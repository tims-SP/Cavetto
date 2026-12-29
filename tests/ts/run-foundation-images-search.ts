// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import { checkCollectionEdits } from "./foundation-image-collections.js";
import assert from "node:assert/strict";
import { a, b, common, hidden, open } from "./foundation-images-scene.js";
import { checkImageLabels, checkPagedLabels } from "./foundation-image-labels.js";

checkImageLabels();

// A queued filter and the original row click can arrive together.
for (const [list, excluded, retained] of [
  ["image", "120", "345"], ["image-collection-list", "Travel", "Winter"],
] as const) {
  for (const keep of [false, true]) {
    const ui = open();
    ui.load([a, b], a.id);
    if (list !== "image") ui.click("image-collections");
    ui.filterAndPick(list, keep ? retained : excluded, 1, keep ? { action: "images_select", id: b.id } : null);
    ui.expectExport(keep ? b.id : a.id);
  }
}

// A queued projection may arrive between hit testing and dispatch. An action
// already in flight has a listener, while a detached numeric target must not.
{
  const c = { ...a, id: "c", name: "third.png", collections: ["Zoo"] };
  const items = [a, b, c];
  const controls = ["image-select", "image-export", "image-rotate", "image-brighter", "image-darker",
    "image-square", "image-mirror", "image-mono", "image-favorite", "image-hidden", "image-prev", "image-next"];
  const view = open();
  view.load(items, "a");
  const targets = controls.map(id => view.node(id));
  view.click("image-next", { action: "images_select", id: "b" });
  view.click("image-next", { action: "images_select", id: "c" });
  for (const [i, id] of controls.entries()) view.click(id, null, targets[i]);
  view.expectExport("c");
  view.click("image-rotate", { action: "images_edit", id: "c", edit: "rotate" });
  view.click("image-select", { action: "images_select", id: "c" });

  for (const id of controls) {
    const pending = open();
    pending.load(items, "a");
    pending.queue([b, c], "b");
    pending.click(id);
    pending.expectExport("b");
  }
  // The same ID can become ready just before the old fallback button fires.
  const loaded = open();
  loaded.load(items, "a");
  const previewed = { ...a, preview: "ready-a" };
  loaded.queue([previewed, b, c], "a");
  loaded.click("image-select");
  loaded.expectPreview(previewed.preview);

  const stable = open();
  stable.load(items, "b");
  const original = stable.node("image-export");
  stable.load([c, { ...b, meta: "new size" }, a], "b");
  assert.equal(stable.node("image-export"), original);
  stable.expectExport("b");

  for (const queued of [false, true]) {
    const list = open();
    list.load([a, b], "a");
    list.click("image-collections");
    const id = "image-collection-list-pick-1";
    const winter = list.node(id);
    if (queued) {
      list.queue([a, c], "a");
      list.click(id);
    } else {
      list.load([a, c], "a");
      list.click(id, null, winter);
    }
    list.expectExport("a");
    list.click(id, { action: "images_select", id: "c" });
    list.expectExport("c");
  }

  const rows = open();
  rows.load(items, "a");
  rows.queue([a, c], "a");
  rows.click("image-pick-1");
  rows.load(items, "a");
  rows.expectExport("a");
}

checkPagedLabels();

const ui = open();
ui.load([a, b, hidden], "a", 0);
ui.search("345 BYTES", 1);
ui.search("winter", 1);
assert.ok(ui.rendered.some(batch => batch.includes("345 bytes · lake.png")));
ui.expectExport("a");
const oldShare = ui.node("image-share-board-0-token-a");
ui.click("image-remove");
const oldConfirm = ui.node("image-remove-confirm");
ui.click("image-pick-1", { action: "images_select", id: "b", selectionGeneration: 1 });
ui.load([b, a, hidden], "b", 1);
ui.click("image-clear");
ui.click("image-remove-confirm", null, oldConfirm);
ui.click("image-share-board-0-token-a", null, oldShare);
ui.click("image-share-board-1-token-b", { action: "images_share_item", selectionId: "token-b", selectionGeneration: 1 });
ui.expectExport("b");

ui.search("harbor", 0);
ui.click("image-tags");
ui.input("image-tag-input", "Harbor");
ui.click("image-tag-add", { action: "images_tag", id: "b", tag: "Harbor" });
const tagged = { ...b, tags: ["Harbor"] };
ui.load([a, tagged, hidden], "b", 1);
ui.expectMatches(1);
const reopened = open();
reopened.load([a, tagged, hidden], "a");
reopened.search("harbor", 1);
reopened.click("image-pick-1", { action: "images_select", id: "b" });
reopened.click("image-clear");
reopened.expectExport("b");

reopened.click("image-tags");
reopened.search("harbor", 1);
reopened.click("image-tag-remove-0", { action: "images_tag", id: "b", tag: "Harbor" });
reopened.load([a, b, hidden], "b");
reopened.expectMatches(0);
reopened.load([a, { ...b, name: "valley.png" }], "b");
reopened.search("345 bytes", 1);

// The provider still reports A while B's selection is in flight.
const library = open();
library.load([a, b], "a");
library.click("image-collections");
library.click("image-collection-list-pick-1", { action: "images_select", id: "b" });
library.click("image-collection-clear", { action: "images_select", id: "b" });
library.expectExport("b");

// Returning to the same ID and filename must not revive the first confirmation.
const navigation = open();
navigation.load([a, b], b.id);
navigation.click("image-remove");
const firstConfirm = navigation.node("image-remove-confirm");
const firstCancel = navigation.node("image-remove-cancel");
navigation.click("image-prev", { action: "images_select", id: a.id });
navigation.click("image-next", { action: "images_select", id: b.id });
navigation.click("image-remove");
navigation.click("image-remove-cancel", null, firstCancel);
navigation.click("image-remove-confirm", null, firstConfirm);
navigation.click("image-remove-confirm", { action: "images_remove", id: b.id });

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
narrowed.click("image-tag-add", { action: "images_tag", id: b.id, tag: "River" });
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
returned.click("image-tag-add", { action: "images_tag", id: a.id, tag: "River" });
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
confirmed.click("image-tag-add", { action: "images_tag", id: b.id, tag: "Lake" });
confirmed.click("image-pick-0", { action: "images_select", id: a.id });
confirmed.click("image-tag-add", null, addTag);
confirmed.expectExport(a.id);

// Identical names, different metadata. A late snapshot still names the other
// image and reorders both rows before the user confirms the filtered choice.
// A third visible item keeps the search controls mounted after removal.
const neighbor = { ...common, id: "c", name: "forest.png", meta: "876 bytes" };
for (const [target, remaining, index] of [[a, b, 0], [b, a, 1]] as const) {
  const filtered = open();
  filtered.load([a, b, neighbor, hidden], remaining.id);
  filtered.search(target.meta, 1);
  filtered.click(`image-pick-${index}`, { action: "images_select", id: target.id });
  filtered.click("image-remove");
  const confirmation = filtered.node("image-remove-confirm");
  filtered.load([b, a, neighbor, hidden], remaining.id);
  filtered.click("image-remove-confirm", { action: "images_remove", id: target.id });
  filtered.load([neighbor, remaining, hidden], remaining.id);
  filtered.expectMatches(0);
  filtered.click("image-remove-confirm", null, confirmation);
  filtered.click("image-clear");
  filtered.expectExport(remaining.id);
}

checkCollectionEdits();

console.log("Images metadata, duplicate names, tag refresh, reopen and selection passed");
