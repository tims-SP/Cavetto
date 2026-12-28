// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
// Compiled Images controls with provider snapshots, including a fresh VM on reopen.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("images");
const common = { name: "lake.png", favorite: false, hidden: false, edits: { brightness: 0 },
  tags: [] as string[], collections: ["Travel"], labels: "" };
const a = { ...common, id: "a", meta: "120 bytes" };
const b = { ...common, id: "b", meta: "345 bytes", collections: ["Travel", "Winter"] };
const hidden = { ...b, id: "hidden", hidden: true };

function open() {
  const nodes = new Map<string, number>();
  const counts = new Map<number, string>();
  const names = new Map<number, string>();
  const sources = new Map<number, string>();
  const rendered: string[] = [];
  const scene = vm.createContext({
    console, setTimeout, clearTimeout, queueMicrotask,
    cavettoEmit(batch: string) {
      rendered.push(batch);
      for (const [op, node, attr, value] of JSON.parse(batch)) {
        if (op === "remove") sources.delete(attr);
        if (op !== "attr") continue;
        if (attr === "id") nodes.set(value, node);
        if (attr === "name") names.set(node, value);
        if (attr === "src") sources.set(node, value);
        if (attr === "value") counts.set(node, value);
      }
    },
  });
  vm.runInContext(source, scene, { filename: file });
  function check(expected: unknown = null) {
    scene.__cavettoTick();
    assert.deepEqual(JSON.parse(scene.__cavettoReceive({ type: "drain" })), expected);
  }
  function queue(items: typeof a[], selected: string, generation?: number) {
    const imageSharing = generation === undefined ? undefined : {
      selection: { id: selected, selectionId: "token-" + selected, selectionGeneration: generation },
    };
    scene.__cavettoReceive({ type: "state", value: { items, selected, canOrganizeCollections: true, imageSharing } });
  }
  function load(items: typeof a[], selected: string, generation?: number) {
    queue(items, selected, generation);
    check();
  }
  function node(id: string) {
    const target = nodes.get(id);
    assert.ok(target, id);
    return target;
  }
  function click(publicId: string, expected: unknown = null, stale?: number) {
    const accepted = scene.__cavettoDispatchEvent({ publicId, eventType: "click", targetNodeId: stale ?? node(publicId) });
    assert.equal(accepted, stale === undefined, publicId);
    check(expected);
  }
  let inputEpoch = 0;
  function input(publicId: string, value: string) {
    assert.ok(scene.__cavettoDispatchEvent({ publicId, eventType: "input", value, inputEpoch: ++inputEpoch }));
    check();
  }
  function expectPreview(src: string) {
    assert.equal(sources.get(node("image-preview")), src);
  }
  function expectMatches(count: number) {
    assert.equal(counts.get(node("image-matches")), String(count));
  }
  function search(value: string, count: number) {
    input("image-search", value);
    assert.equal(counts.get(node("image-matches")), String(count), value);
  }
  function pickName(index: number) {
    const name = names.get(node("image-pick-" + index));
    assert.ok(name);
    assert.ok(rendered.some(batch => JSON.parse(batch).some(
      ([op, , kind, , text]: unknown[]) => op === "create" && kind === "text" && text === name)));
    return name;
  }
  return { load, queue, node, click, input, search, expectMatches, expectPreview, rendered, pickName };
}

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
  view.click("image-export", { action: "images_export", id: "c" });
  view.click("image-rotate", { action: "images_edit", id: "c", edit: "rotate" });
  view.click("image-select", { action: "images_select", id: "c" });

  for (const id of controls) {
    const pending = open();
    pending.load(items, "a");
    pending.queue([b, c], "b");
    pending.click(id);
    pending.click("image-export", { action: "images_export", id: "b" });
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
  stable.click("image-export", { action: "images_export", id: "b" });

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
    list.click("image-export", { action: "images_export", id: "a" });
    list.click(id, { action: "images_select", id: "c" });
    list.click("image-export", { action: "images_export", id: "c" });
  }

  const rows = open();
  rows.load(items, "a");
  rows.queue([a, c], "a");
  rows.click("image-pick-1");
  rows.load(items, "a");
  rows.click("image-export", { action: "images_export", id: "a" });
}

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

const ui = open();
ui.load([a, b, hidden], "a", 0);
ui.search("345 BYTES", 1);
ui.search("winter", 1);
assert.ok(ui.rendered.some(batch => batch.includes("345 bytes · lake.png")));
ui.click("image-export", { action: "images_export", id: "a" });
const oldShare = ui.node("image-share-board-0-token-a");
ui.click("image-remove");
const oldConfirm = ui.node("image-remove-confirm");
ui.click("image-pick-1", { action: "images_select", id: "b", selectionGeneration: 1 });
ui.load([b, a, hidden], "b", 1);
ui.click("image-clear");
ui.click("image-remove-confirm", null, oldConfirm);
ui.click("image-share-board-0-token-a", null, oldShare);
ui.click("image-share-board-1-token-b", { action: "images_share_item", selectionId: "token-b", selectionGeneration: 1 });
ui.click("image-export", { action: "images_export", id: "b" });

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
reopened.click("image-export", { action: "images_export", id: "b" });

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
library.click("image-export", { action: "images_export", id: "b" });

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

// Returning to All images requests A. A late Favorites snapshot still names B and reorders both rows.
const groups = open();
const favorite = { ...b, favorite: true };
groups.load([a, favorite], b.id);
groups.click("image-favorites");
groups.click("image-remove");
const favoriteConfirm = groups.node("image-remove-confirm");
groups.click("image-favorites", { action: "images_select", id: a.id });
groups.click("image-remove-confirm", null, favoriteConfirm);
groups.click("image-export", { action: "images_export", id: a.id });
groups.load([favorite, a], b.id);
groups.click("image-remove");
groups.click("image-remove-confirm", { action: "images_remove", id: a.id });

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
  filtered.click("image-export", { action: "images_export", id: remaining.id });
}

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

console.log("Images metadata, duplicate names, tag refresh, reopen and selection passed");
