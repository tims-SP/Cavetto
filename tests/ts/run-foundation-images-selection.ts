// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
// Drive the compiled Images UI. Provider snapshots below model asynchronous replies, not disk I/O.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const nodes = new Map<string, number>();
const warnings: string[] = [];
let observed: string[] | undefined;
interface HostInput {
  publicId: string;
  eventType: string;
  targetNodeId: number;
  value?: string;
  inputEpoch?: number;
}
interface Controls {
  __cavettoReceive?: (message: { type: string; value?: unknown }) => string;
  __cavettoDispatchEvent?: (event: HostInput | HostInput[]) => boolean;
  __cavettoTick?: () => void;
}

const app: Controls & Record<string, unknown> = {
  setTimeout, clearTimeout, queueMicrotask,
  console: { ...console, warn: (...args: unknown[]) => warnings.push(args.join(" ")) },
  cavettoEmit(batch: string) {
    observed?.push(batch);
    const ops: unknown = JSON.parse(batch);
    assert.ok(Array.isArray(ops));
    for (const op of ops) {
      if (Array.isArray(op) && op[0] === "attr" && op[2] === "id"
        && typeof op[1] === "number" && typeof op[3] === "string") nodes.set(op[3], op[1]);
    }
  },
};
const { source, file } = debugBundle("images");
vm.runInNewContext(source, app, { filename: file });
const { __cavettoDispatchEvent: dispatch, __cavettoReceive: receive, __cavettoTick: tick } = app;
assert.ok(dispatch && receive && tick);

function node(id: string) {
  const result = nodes.get(id);
  assert.ok(result !== undefined, id);
  return result;
}
const dispatchAction = (publicId: string, stale?: number): unknown => {
  const accepted = dispatch({ publicId, eventType: "click", targetNodeId: stale ?? node(publicId) });
  tick();
  assert.equal(accepted, stale === undefined, publicId + " listener lifetime");
  return JSON.parse(receive({ type: "drain" }));
};
const click = (publicId: string, expected: unknown = null, stale?: number) => {
  assert.deepEqual(dispatchAction(publicId, stale), expected, publicId);
};

const expectExport = ({ id }: { id: string }) => click("image-export", { action: "images_export", id });
const expectImport = ({ name }: { name: string }) => click("image-import", { action: "images_import", path: name });

function image(id: string) {
  return { id, name: "Imports/" + id + ".png", meta: "2 × 2", edits: { brightness: 0 },
    tags: [], labels: "", favorite: false, hidden: false, preview: "" };
}
const a = image("a"), b = image("b"), others = ["c", "d", "e"].map(image);
const load = (items: ReturnType<typeof image>[], selected: string, status = "") => {
  const available = [a.name, b.name, "Imports/f.png", "Imports/g.png"];
  receive({ type: "state", value: { items, selected, available, status } });
  tick();
  assert.equal(JSON.parse(receive({ type: "drain" })), null);
};

load(others, "c");
expectImport(a);
load([...others, a], a.id);
expectImport(b);
load([...others, a, b], b.id);
const oldRemove = node("image-remove");
click("image-earlier");
click("image-pick-3", { action: "images_select", id: a.id });
load([{ ...b, preview: "late" }, a, ...others], b.id);
click("image-remove", null, oldRemove);
click("image-remove");
const cancelled = node("image-remove-confirm");
click("image-remove-cancel");
click("image-remove-confirm", null, cancelled);
expectExport(a);

// An old confirmation cannot accept or cancel the new image's prompt.
click("image-remove");
const previous = node("image-remove-confirm");
click("image-prev", { action: "images_select", id: b.id });
click("image-remove");
click("image-remove-confirm", null, previous);
click("image-remove-cancel");
click("image-next", { action: "images_select", id: a.id });

click("image-remove");
const abandoned = node("image-remove-confirm");
load([b, ...others], b.id);
load([a, b, ...others], a.id);
click("image-remove-confirm", null, abandoned);
click("image-remove"); // A returned, but its abandoned prompt must not return.
const beforeCandidate = node("image-remove-confirm");
click("image-file-next");
click("image-remove-confirm", null, beforeCandidate);
click("image-file-prev");
click("image-remove");
const stable = node("image-remove-confirm");
load([b, { ...a, preview: "ready" }, ...others], a.id);
assert.equal(node("image-remove-confirm"), stable, "same image keeps its confirmation");
click("image-remove-confirm", { action: "images_remove", id: a.id });
load([b, a, ...others], b.id, "Could not save changes. Check available storage and try again.");
click("image-remove-confirm", null, stable);
expectExport(a);
click("image-remove");
click("image-remove-confirm", null, stable);
click("image-remove-confirm", { action: "images_remove", id: a.id });
load([b, ...others], b.id, "Image removed");
expectExport(b);
click("image-file-prev");
expectImport(a);
load([b, ...others, a], a.id);
expectExport(a);
assert.deepEqual(warnings, []);
console.log("Images selection, stale removal, recovery and reimport passed");

// Android-only upgrade presentation. Other hosts omit cameraUpdate entirely.
assert.ok(!nodes.has("image-camera-update-review"));
receive({ type: "state", value: { items: [a], selected: a.id, cameraUpdate: "available" } });
tick();
click("image-camera-update-review", { action: "review_images_camera_update" });
const oldReview = node("image-camera-update-review");
receive({ type: "state", value: { items: [a], selected: a.id, cameraUpdate: "confirm" } });
tick();
click("image-camera-update-review", null, oldReview);
click("image-camera-update-cancel", { action: "cancel_images_camera_update" });
click("image-camera-update-confirm", { action: "confirm_images_camera_update" });
const oldConfirm = node("image-camera-update-confirm");
receive({ type: "state", value: { items: [a], selected: a.id, cameraAvailable: true } });
tick();
click("image-camera-update-confirm", null, oldConfirm);
click("image-camera", { action: "images_capture" });
// A non-Android snapshot must remove both upgrade and camera controls.
const oldCamera = node("image-camera");
receive({ type: "state", value: { items: [a], selected: a.id } });
tick();
click("image-camera", null, oldCamera);
console.log("ANDROID_IMAGES_UPGRADE_UI_CONTRACT_PASS (UI only; no Android input claim)");


const collected = { ...a, collections: ["Travel"] };
const loadCollections = (items: Array<ReturnType<typeof image> & { collections?: string[] }>, selected: string) => {
  receive({ type: "state", value: { items, selected, available: [], canOrganizeCollections: true } });
  tick();
  assert.equal(JSON.parse(receive({ type: "drain" })), null);
};
loadCollections([a, b], a.id);
click("image-collection-edit");
const input = node("image-collection-name");
assert.equal(dispatch({ publicId: "image-collection-name", eventType: "input", targetNodeId: input,
  value: "Travel", inputEpoch: 1 }), true);
tick();
click("image-collection-add", { action: "images_collection", id: a.id, collection: "Travel", member: true });
loadCollections([collected, b], a.id);
assert.equal(dispatch({ publicId: "image-collection-add", eventType: "click",
  targetNodeId: node("image-collection-add") }), false, "an existing membership disables Add");
tick();
assert.equal(JSON.parse(receive({ type: "drain" })), null);
click("image-collection-remove-0", { action: "images_collection", id: a.id, collection: "Travel", member: false });

loadCollections([collected, b], b.id);
click("image-collections");
click("image-collection-list-pick-0", { action: "images_select", id: a.id });
loadCollections([collected, b], a.id);
expectExport(a);
click("image-collection-clear");
click("image-next", { action: "images_select", id: b.id });
expectExport(b);
// Both clicks targeted Travel's scene. Clearing that filter must not undo
// the preceding choice of Winter, even before the next host tick.
const seasons = [collected, { ...b, collections: ["Winter"] }];
loadCollections(seasons, b.id);
click("image-collections");
click("image-collection-list-pick-0", { action: "images_select", id: a.id });
loadCollections(seasons, a.id);
click("image-collections");
const clear = "image-collection-clear", travelClear = node(clear);
assert.ok(dispatch(["image-collection-list-pick-1", clear].map(publicId => ({
  publicId, eventType: "click", targetNodeId: node(publicId),
}))));
tick();
assert.deepEqual(JSON.parse(receive({ type: "drain" })), { action: "images_select", id: b.id });
expectExport(b);
loadCollections(seasons, b.id);
click("image-remove");
click(clear, null, travelClear);
click("image-remove-cancel");
click(clear);
expectExport(b);
// A direct reselection or collection edit ends the previous removal, even
// when the image ID, filename and import candidate are all unchanged.
const sameName = [collected, { ...collected, id: b.id }];
loadCollections(sameName, b.id);
click("image-tags");
click("image-collection-edit");
for (const [publicId, value] of [["image-tag-input", "Lake"], ["image-collection-name", "Winter"]] as const) {
  assert.ok(dispatch({ publicId, eventType: "input", targetNodeId: node(publicId), value, inputEpoch: 1 }));
  tick();
}
for (const [button, expected] of [
  ["image-collection-add", { action: "images_collection", id: b.id, collection: "Winter", member: true }],
  ["image-collection-remove-0", { action: "images_collection", id: b.id, collection: "Travel", member: false }],
  ["image-select", { action: "images_select", id: b.id }],
] as const) {
  click("image-remove");
  const oldConfirm = node("image-remove-confirm");
  assert.ok(dispatch([button, "image-remove-confirm"].map(publicId => ({
    publicId, eventType: "click", targetNodeId: node(publicId),
  }))));
  tick();
  assert.deepEqual(JSON.parse(receive({ type: "drain" })), expected, button);
  loadCollections(sameName, b.id);
  click("image-remove-confirm", null, oldConfirm);
}
click("image-tag-add", { action: "images_add_tag", id: b.id, tag: "Lake" });
click("image-remove");
click("image-remove-confirm", { action: "images_remove", id: b.id });
console.log("Images named collection membership, filtering and export target passed");

type ShareSelection = { id: string; selectionId: string; selectionGeneration: number; requestId?: string };
const loadSharing = (selected: string, selection?: ShareSelection, items = [a, b]) => {
  receive({ type: "state", value: { items, selected, imageSharing: { selection } } });
  tick();
  assert.equal(JSON.parse(receive({ type: "drain" })), null);
};
const select = (button: string, id: string | null, previousGeneration: number) => {
  const action = dispatchAction(button);
  assert.ok(action && typeof action === "object" && "selectionGeneration" in action);
  const { selectionGeneration } = action;
  assert.ok(typeof selectionGeneration === "number" && Number.isSafeInteger(selectionGeneration));
  assert.ok(selectionGeneration > previousGeneration);
  assert.deepEqual(action, { action: "images_select", id, selectionGeneration });
  return selectionGeneration;
};
assert.ok([...nodes.keys()].every(id => !id.startsWith("image-share-board-")), "legacy host exposes no share");
loadSharing(b.id);
const firstGeneration = select("image-prev", a.id, 0);
const first = { id: a.id, selectionId: "host-select-a", selectionGeneration: firstGeneration };
loadSharing(a.id, first);
const firstKey = firstGeneration + "-" + first.selectionId;
const firstButton = "image-share-board-" + firstKey;
const firstNode = node(firstButton);
click(firstButton, { action: "images_share_item", selectionId: first.selectionId, selectionGeneration: firstGeneration });
loadSharing(a.id, { ...first, requestId: "request-one" });
const firstCancel = "image-share-board-cancel-" + firstKey + "-request-one";
const firstCancelNode = node(firstCancel);
click(firstButton, null, firstNode);
click(firstCancel, {
  action: "images_cancel_share", selectionId: first.selectionId, selectionGeneration: firstGeneration,
  requestId: "request-one",
});
loadSharing(a.id, first);
loadSharing(a.id, { ...first, requestId: "request-two" });
click(firstCancel, null, firstCancelNode);
const secondCancel = "image-share-board-cancel-" + firstKey + "-request-two";
const secondCancelNode = node(secondCancel);

// Reloading the same visible image is still a fresh selection gesture.
const nextGeneration = select("image-select", a.id, firstGeneration);
loadSharing(a.id, { ...first, requestId: "request-two" });
click(secondCancel, null, secondCancelNode);
loadSharing(a.id, { ...first, id: b.id, selectionGeneration: nextGeneration });
const activeButton = "image-share-board-" + nextGeneration + "-" + first.selectionId;
assert.equal(nodes.has(activeButton), false, "a projection for another displayed image is unusable");
loadSharing(a.id, { ...first, selectionGeneration: nextGeneration });
click(activeButton, { action: "images_share_item", selectionId: first.selectionId, selectionGeneration: nextGeneration });

// Desktop approval belongs to one visible selection and one pending request.
{
  const binding = { selectionId: first.selectionId, selectionGeneration: nextGeneration };
  const current = { id: a.id, ...binding };
  const pending = { ...current, requestId: "desktop-one" };
  const key = nextGeneration + "-" + binding.selectionId;
  const confirmId = (requestId: string) => "image-share-board-confirm-" + key + "-" + requestId;
  const cancelId = (requestId: string) => "image-share-board-cancel-" + key + "-" + requestId;
  const project = (selection: ShareSelection, approval: string) => {
    receive({ type: "state", value: { items: [a, b], selected: a.id,
      imageSharing: { selection, approval } } });
    tick();
    assert.equal(JSON.parse(receive({ type: "drain" })), null);
  };
  // The fixture retains historical IDs. Check absence before the first valid approval.
  const noReviewYet = () => {
    assert.equal(nodes.has("image-share-review"), false);
    assert.ok([...nodes.keys()].every(id => !id.startsWith("image-share-board-confirm-")));
  };
  noReviewYet();
  project(current, pending.requestId);
  noReviewYet();
  project({ ...pending, id: b.id }, pending.requestId);
  noReviewYet();
  project({ ...pending, selectionGeneration: firstGeneration }, pending.requestId);
  noReviewYet();
  project({ ...pending, selectionId: "bad token" }, pending.requestId);
  noReviewYet();
  project({ ...pending, requestId: "bad request" }, "bad request");
  noReviewYet();
  project(pending, "desktop-other");
  noReviewYet();
  // Web supplies a pending request without a native approval.
  loadSharing(a.id, pending);
  noReviewYet();
  const cancel = cancelId(pending.requestId);
  click(cancel, { action: "images_cancel_share", ...binding, requestId: pending.requestId });
  loadSharing(a.id, current);
  click(activeButton, { action: "images_share_item", ...binding });
  project(pending, pending.requestId);
  node("image-share-review");
  const confirm = confirmId(pending.requestId);
  const revoked = node(confirm);
  project(pending, "desktop-other");
  click(confirm, null, revoked);
  project(pending, pending.requestId);
  const oldApproval = node(confirm);
  const oldCancel = node(cancel);
  const replacement = { ...current, requestId: "desktop-two" };
  project(replacement, replacement.requestId);
  click(confirm, null, oldApproval);
  click(cancel, null, oldCancel);
  const replacementConfirm = confirmId(replacement.requestId);
  const cancelledApproval = node(replacementConfirm);
  const replacementCancel = cancelId(replacement.requestId);
  const cancelledButton = node(replacementCancel);
  click(replacementCancel, { action: "images_cancel_share", ...binding, requestId: replacement.requestId });
  loadSharing(a.id, current);
  click(replacementConfirm, null, cancelledApproval);
  click(replacementCancel, null, cancelledButton);
  click(activeButton, { action: "images_share_item", ...binding });
  const approved = { ...current, requestId: "desktop-three" };
  project(approved, approved.requestId);
  const approvedButton = confirmId(approved.requestId);
  const approvedNode = node(approvedButton);
  click(approvedButton, { action: "images_confirm_share", ...binding, requestId: approved.requestId });
  loadSharing(a.id, current);
  click(approvedButton, null, approvedNode);

  const receipt = (notice: string, openId: string, selection: ShareSelection = current) => {
    receive({ type: "state", value: { items: [a, b], selected: a.id,
      imageSharing: { selection, notice, openId } } });
    tick();
    assert.equal(JSON.parse(receive({ type: "drain" })), null);
  };
  const open = "image-open-board-copy";
  receipt("unconfirmed", "copy");
  receipt("sent", "copy", pending);
  receipt("sent", "copy", { ...current, id: b.id });
  assert.equal(nodes.has(open), false, "a shortcut requires a delivered copy for this exact selection");
  receipt("sent", "copy");
  const shortcut = node(open);
  receipt("sent", "later");
  click(open, null, shortcut);
  click("image-open-board-later", { action: "images_open_shared", id: "later" });
  const previous = node("image-open-board-later");
  loadSharing(a.id, current);
  click("image-open-board-later", null, previous);
  // Web preserves the browser confirmation outcome and exposes only an
  // opaque, single-use shortcut to the exact committed Board copy.
  const web = (outcome: string) => {
    receive({ type: "state", value: { items: [a, b], selected: a.id,
      imageSharing: { selection: current, outcome, openId: "web-copy" } } });
    tick();
  };
  web("sent");
  click("image-open-board-web-copy", { action: "images_open_shared", id: "web-copy" });
  const heldCopy = node("image-open-board-web-copy");
  web("unconfirmed");
  click("image-open-board-web-copy", null, heldCopy);
  assert.deepEqual(warnings, []);
}

const hidden = { ...b, hidden: true };
loadSharing(a.id, { ...first, selectionGeneration: nextGeneration }, [a, hidden]);
const hiddenGeneration = select("image-hidden-library", b.id, nextGeneration);
loadSharing(b.id, undefined, [hidden]);
select("image-hidden-library", null, hiddenGeneration);
console.log("Images public single-image share, cancel, selection retirement and legacy actions passed");

// Removing the last membership retires the filter. B's old pin must not override the newly opened A.
const otherMember = { ...b, collections: ["Travel"] };
loadCollections([collected, otherMember], b.id);
click("image-collections");
click("image-collection-list-pick-0");
click("image-collection-edit");
click("image-collection-remove-0", { action: "images_collection", id: b.id, collection: "Travel", member: false });
loadCollections([collected, b], b.id);
click("image-select", { action: "images_select", id: a.id });
loadCollections([collected, b], a.id);
expectExport(a);
click("image-collection-edit");
click("image-collection-remove-0", { action: "images_collection", id: a.id, collection: "Travel", member: false });
loadCollections([a, b], a.id);
expectExport(a);
click("image-next", { action: "images_select", id: b.id });
assert.deepEqual(warnings, []);
console.log("Images retained the opened preview after the last collection membership was removed");

// A row keeps its public index across filtering. A queued click still belongs to the old image.
const near = { ...image("near"), favorite: true };
const middle = image("middle");
const far = { ...image("far"), favorite: true };
load([near, middle, far], near.id);
const oldMiddle = node("image-pick-1");
load([{ ...near }, { ...middle, meta: "updated" }, { ...far }], near.id);
assert.equal(node("image-pick-1"), oldMiddle, "a metadata refresh keeps the same mounted image");
click("image-favorites");
click("image-pick-1", null, oldMiddle);
expectExport(near);
click("image-pick-1", { action: "images_select", id: far.id });
load([near, middle, far], far.id);
click("image-favorites");
expectExport(far);
click("image-pick-0", { action: "images_select", id: near.id });
click("image-pick-1", null, oldMiddle);
const newMiddle = node("image-pick-1");
load([near, far, middle], near.id);
click("image-pick-1", null, newMiddle);
click("image-pick-2", { action: "images_select", id: middle.id });
assert.deepEqual(warnings, []);
console.log("Images retire replaced row listeners across filters and reordering");

// The selected image and import candidate are independent. A failed selection
// write can leave the provider on A while the user works with B.
const f = image("f"), g = image("g");
load([a, b], a.id);
click("image-next", { action: "images_select", id: b.id });
load([a, b], a.id, "Could not save changes. Check available storage and try again.");
expectExport(b);
click("image-tags");
const tagEditor = node("image-tag-input");
assert.ok(dispatch({ publicId: "image-tag-input", eventType: "input", targetNodeId: tagEditor,
  value: "River", inputEpoch: 1 }));
tick();
for (const status of ["Could not read the selected file.", "Image already imported"]) {
  expectImport(f);
  load([b, a], a.id, status);
  expectExport(b);
  assert.equal(node("image-tag-input"), tagEditor);
}
click("image-tag-add", { action: "images_add_tag", id: b.id, tag: "River" });
expectImport(f);
load([b, a, f], f.id);
expectExport(f);
expectImport(g);
click("image-next", { action: "images_select", id: b.id });
load([b, a, f, g], g.id);
expectExport(b);
assert.deepEqual(warnings, []);

// A conflict in the hidden library must not switch to the public list.
load([a, hidden], a.id);
click("image-hidden-library", { action: "images_select", id: b.id });
load([a, hidden], b.id);
expectImport(f);
load([a, hidden], b.id, "Image already imported");
expectExport(b);
expectImport(f);
load([a, hidden, f], f.id);
expectExport(f);
assert.deepEqual(warnings, []);
console.log("Images retain the displayed selection and draft until a matching import succeeds");

// A duplicate is never confirmation of a new image, even if a refreshed
// provider happens to return the candidate's path with its original selection.
load([a, b], a.id);
click("image-next", { action: "images_select", id: b.id });
expectImport(f);
receive({ type: "state", value: { items: [{ ...a, name: f.name }, b], selected: a.id,
  available: [f.name], receipt: { status: "conflict", reason: "image already imported" } } });
tick();
expectExport(b);

// An intervening projection without the imported image cannot acknowledge it.
load([a], a.id);
load([a, b], a.id);
click("image-next", { action: "images_select", id: b.id });
expectImport(f);
load([a, b], a.id);
receive({ type: "state", value: { items: [b, a], selected: a.id, available: [f.name],
  receipt: { status: "saved" } } });
tick();
load([a, b, f], f.id);
expectExport(f);
assert.deepEqual(warnings, []);
console.log("Images distinguish conflicts and interim snapshots from a newly imported selection");

// An earlier removal can shift a still-existing name into a different slot
// between hit testing and dispatch. Closing the editor also retires the action.
for (const kind of ["tag", "collection"]) {
  const edit = kind === "tag" ? "image-tags" : "image-collection-edit";
  const close = kind === "tag" ? "image-tag-cancel" : edit;
  const remove = "image-" + kind + "-remove-";
  const queue = (names: string[]) => receive({ type: "state", value: {
    items: [{ ...a, tags: names, collections: names }], selected: a.id, canOrganizeCollections: true,
  } });
  queue(["Winter", "Travel"]);
  tick();
  click(edit);
  queue(["Travel"]);
  click(remove + "1");
  const events = [close, remove + "0"].map(publicId => ({
    publicId, eventType: "click", targetNodeId: node(publicId),
  }));
  assert.ok(dispatch(events));
  tick();
  assert.equal(JSON.parse(receive({ type: "drain" })), null, kind + " editor closed");
  click(edit);
  queue(["Travel"]);
  click(remove + "0", kind === "tag"
    ? { action: "images_tag", id: a.id, tag: "Travel" }
    : { action: "images_collection", id: a.id, collection: "Travel", member: false });
}
assert.deepEqual(warnings, []);

// A pending click may only create the rendering that showed the button.
{
  const copy = "image-export-copy";
  const show = (receipt: Record<string, unknown>) => {
    receive({ type: "state", value: { items: [a], selected: a.id, receipt } });
    tick();
    assert.equal(JSON.parse(receive({ type: "drain" })), null);
  };
  load([], "");
  const conflict = { status: "conflict", file: "Documents/images/image-aaaaaaaaaaaaaaaa.png" };
  const offer = { ...conflict, copyFor: a.id, copyDigest: "1".repeat(64) };
  show(offer);
  const first = node(copy);
  show({ ...offer });
  assert.equal(node(copy), first, "same conflict keeps its control");
  show({ ...offer, copyDigest: "2".repeat(64) });
  click(copy, null, first);
  const second = node(copy);
  click(copy, { action: "images_export", id: a.id, copy: true });
  show(conflict);
  click(copy, null, second);
  expectExport(a);
  show(offer);
  const renewed = node(copy);
  show({ ...offer, copyFor: b.id });
  click(copy, null, renewed);
  show(offer);
  const beforeReselect = node(copy);
  click("image-select", { action: "images_select", id: a.id });
  click(copy, null, beforeReselect);
  show(conflict);
  assert.deepEqual(warnings, []);
}

// A retained PNG recovery receipt must not hide the next collection result.
{
  const receipt = { status: "recovered", warning: "index_update_failed", file: "Documents/images/image-aaaaaaaaaaaaaaaa.png",
    sha256: "b".repeat(64), bytes: 100, privateField: "not part of the public receipt" };
  const show = (status: string, collections: string[]) => {
    observed = [];
    receive({ type: "state", value: { items: [{ ...a, collections }], selected: a.id,
      canOrganizeCollections: true, receipt, status } });
    tick();
    assert.equal(JSON.parse(receive({ type: "drain" })), null);
    const batch = observed.join("");
    assert(!batch.includes(receipt.privateField));
    assert(batch.includes(status), status);
    return batch;
  };
  load([], "");
  const initial = show("Content verified. Original export unconfirmed.", ["Travel"]);
  assert(initial.includes("image-receipt") && !initial.includes("image-action-status"));
  const change = { action: "images_collection", id: a.id, collection: "Travel", member: false };
  click("image-collection-edit");
  click("image-collection-remove-0", change);
  const failure = show("Could not save collections. Reload the workspace if the library changed, then retry.", ["Travel"]);
  assert(failure.includes("image-action-status"));
  click("image-collection-remove-0", change);
  show("Image removed from collection", []);
  observed = undefined;
  assert.deepEqual(warnings, []);
}

// The prior image is still being edited when a different file is
// selected for the next import. A late success must not drop the draft.
for (const via of ["next", "list", "latest"]) {
  load([], "");
  load([a, b], a.id);
  click("image-next", { action: "images_select", id: b.id });
  if (via === "latest") {
    receive({ type: "state", value: { items: [a, b], selected: b.id,
      available: [f.name, g.name], recentImport: g.name } });
    tick();
    click("image-file-prev");
  }
  click("image-tags");
  const input = node("image-tag-input");
  assert.ok(dispatch({ publicId: "image-tag-input", eventType: "input", targetNodeId: input,
    value: "Stay", inputEpoch: 1 }));
  tick();
  expectImport(f);
  if (via === "list") {
    click("image-browse");
    click("image-source-pick-1");
  } else click(via === "latest" ? "image-latest" : "image-file-next");
  load([a, b, f], f.id);
  expectExport(b);
  assert.equal(node("image-tag-input"), input);
  click("image-tag-add", { action: "images_add_tag", id: b.id, tag: "Stay" });
  expectImport(g);
  load([a, b, f, g], g.id);
  expectExport(g);
  assert.deepEqual(warnings, []);
}

// A draft changed after an import starts still belongs to the displayed
// image. Cover an editor left open before import as well as a new editor.
for (const kind of ["collection", "tag"]) {
  load([], "");
  const show = (items: ReturnType<typeof image>[], selected: string) => {
    receive({ type: "state", value: { items, selected, available: [f.name, g.name], canOrganizeCollections: true } });
    tick();
  };
  show([b], b.id);
  if (kind === "collection") click("image-collection-edit");
  expectImport(f);
  if (kind === "tag") click("image-tags");
  const publicId = kind === "tag" ? "image-tag-input" : "image-collection-name";
  const targetNodeId = node(publicId);
  assert.ok(dispatch({ publicId, eventType: "input", targetNodeId, value: "Brook", inputEpoch: 1 }));
  tick();
  show([b, f], f.id);
  expectExport(b);
  assert.equal(node(publicId), targetNodeId);
  if (kind === "tag") click("image-tag-add", { action: "images_add_tag", id: b.id, tag: "Brook" });
  else click("image-collection-add", { action: "images_collection", id: b.id, collection: "Brook", member: true });
  expectImport(g);
  // A repeated notification of the existing draft is not a later edit.
  assert.ok(dispatch({ publicId, eventType: "input", targetNodeId, value: "Brook", inputEpoch: 2 }));
  tick();
  show([b, f, g], g.id);
  expectExport(g);
  assert.deepEqual(warnings, []);
}

// The first lake keeps source index 1, but moves up one slot when the
// unrelated selection is filtered out. Only the new result page owns it.
load([], "");
const lakes = Array.from({ length: 5 }, (_, index) => image("lake-" + index));
load([a, ...lakes], a.id);
const oldResult = node("image-pick-1");
const oldLater = node("image-later");
assert.ok(dispatch({ publicId: "image-search", eventType: "input", targetNodeId: node("image-search"),
  value: "lake", inputEpoch: 1 }));
tick();
click("image-later", null, oldLater);
click("image-pick-1", null, oldResult);
click("image-pick-1", { action: "images_select", id: "lake-0" });
assert.deepEqual(warnings, []);
