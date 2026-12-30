// Spec: docs/product/features/FTR-ECO-003-article-save.md
// Compiled App events and selectable-text ownership only. No fake clipboard,
// pointer selection, OS transfer, native Host save or Reader clip rerun.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

interface Node { attrs: Map<string, unknown>; children: number[]; text: string }
function app(name: "staging-board" | "file-manager") {
  const {file, source} = debugBundle(name);
  const nodes = new Map<number, Node>();
  let root: number | undefined;
  const observe = (ops: unknown[][]) => {
    for (const op of ops) {
      const id = op[1];
      if (op[0] === "create" && typeof id === "number") {
        nodes.set(id, {attrs: new Map(), children: [], text: op[2] === "text" ? String(op[4]) : ""});
        if (root === undefined && op[2] === "fragment") root = id;
      } else if (op[0] === "attr" && typeof id === "number" && typeof op[2] === "string") {
        nodes.get(id)?.attrs.set(op[2], op[3]);
      } else if (op[0] === "text" && typeof id === "number" && typeof op[2] === "string") {
        const node = nodes.get(id);
        if (node) node.text = op[2];
      } else if (op[0] === "insert" && typeof id === "number" && typeof op[2] === "number") {
        const child = op[2];
        for (const node of nodes.values()) node.children = node.children.filter(value => value !== child);
        const parent = nodes.get(id);
        assert.ok(parent && nodes.has(child));
        const before = typeof op[3] === "number" ? parent.children.indexOf(op[3]) : -1;
        parent.children.splice(before < 0 ? parent.children.length : before, 0, child);
      } else if (op[0] === "remove" && typeof op[2] === "number") {
        const child = op[2];
        for (const node of nodes.values()) node.children = node.children.filter(value => value !== child);
      }
    }
    if (root !== undefined) {
      const reachable = new Set<number>();
      const visit = (id: number) => {
        if (reachable.has(id)) return;
        const node = nodes.get(id);
        assert.ok(node);
        reachable.add(id);
        node.children.forEach(visit);
      };
      visit(root);
      for (const id of nodes.keys()) if (!reachable.has(id)) nodes.delete(id);
    }
  };
  const context: Record<string, unknown> & {
    __cavettoReceive?: (message: {type: string; value?: unknown}) => string;
    __cavettoDispatchEvent?: (event: {publicId: string; eventType: string; value?: string; inputEpoch?: number; targetNodeId?: number}) => void;
    __cavettoTick?: () => void;
  } = {console, setTimeout, clearTimeout, queueMicrotask,
    cavettoEmit(batch: string) { observe(JSON.parse(batch)); }};
  vm.runInNewContext(source, context, {filename: file});
  const {__cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick} = context;
  assert.ok(receive && dispatch && tick);
  let epoch = 0;
  const node = (publicId: string) => {
    const found = Array.from(nodes).find(([, value]) => value.attrs.get("id") === publicId);
    assert.ok(found, publicId);
    return found;
  };
  const text = (id: number): string => {
    const value = nodes.get(id);
    assert.ok(value);
    return value.text + value.children.map(text).join("");
  };
  const queue = (value: Record<string, unknown>) => receive({type: "state", value: structuredClone(value)});
  const press = (publicId: string, targetNodeId?: number) =>
    dispatch({publicId, eventType: "click", ...(targetNodeId === undefined ? {} : {targetNodeId})});
  return {
    node, text, queue, press, has: (id: number) => nodes.has(id),
    visible: (id: string) => Array.from(nodes.values()).some(node => node.attrs.get("id") === id),
    message: (type: string, value?: unknown): unknown => JSON.parse(receive({type, value: structuredClone(value)})),
    async load(value: Record<string, unknown>) {
      queue(value);
      await tick();
    },
    async click(publicId: string, expected: unknown = null, targetNodeId?: number) {
      press(publicId, targetNodeId);
      await tick();
      assert.deepEqual(JSON.parse(receive({type: "drain"})), expected, publicId);
    },
    async input(publicId: string, value: string) {
      dispatch({publicId, eventType: "input", value, inputEpoch: ++epoch});
      await tick();
      assert.equal(JSON.parse(receive({type: "drain"})), null);
    },
  };
}
const first = "a".repeat(64);
const second = "b".repeat(64);
const title = "Shared article";
const entries = [first, second].map(id => ({id, title, canRead: true, canSave: true}));
const board = app("staging-board");
{
  // The same application that renders the ordered rows must choose the ordinal.
  assert.deepEqual(board.message("board_file_text_protocol"), {version:1, openShared:true, document:true, remove:true});
  const read = (value: unknown) => board.message("board_file_text", value);
  const prior = {kind:"file-text", snapshotId:"a".repeat(36), text:"Earlier"};
  const previous = {version:1, snapshots:[prior, {...prior}]};
  const append = {snapshotId:"b".repeat(36), text:"秋 · 📚"};
  const next = {version:1, snapshots:[...previous.snapshots, {kind:"file-text", ...append}]};
  assert.deepEqual(read({}), {status:"ready", rows:[]});
  assert.deepEqual(read({previous, append}), {status:"received", ordinal:2, next});
  assert.deepEqual(read({previous:next}), {status:"ready", rows:next.snapshots});
  assert.deepEqual(read({previous:next, append}), {status:"duplicate"});
  assert.deepEqual(read({previous:next, append:{...append, text:"changed"}}), {status:"duplicate"});
  assert.deepEqual(read({previous:null, append}), {status:"invalid"});
  assert.deepEqual(read({append:{...append, path:"private.txt"}}), {status:"invalid"});
  assert.deepEqual(read({append:{...append, text:"秋".repeat(88000)}}), {status:"too-large"});
  assert.deepEqual(read({previous:{version:1, snapshots:Array(32).fill(prior)}, append}), {status:"full"});
  await board.load({items:[], fileSnapshots:next.snapshots, fileSnapshotFocus:append.snapshotId});
  assert.equal(board.text(board.node("board-file-share-" + append.snapshotId)[0]), "Open shared text 2");
  assert.equal(board.text(board.node("board-file-share-text")[0]), append.text);
  assert.equal(board.visible("board-file-remove"), false, "a legacy host provides no deletion authority");

  const remove = {snapshotId:append.snapshotId};
  assert.deepEqual(read({previous:next, remove}), {status:"removed", next:previous});
  const only = {version:1, snapshots:[prior]};
  assert.deepEqual(read({previous:only, remove:{snapshotId:prior.snapshotId}}),
    {status:"removed", next:{version:1, snapshots:[]}});
  for (const request of [{remove}, {previous, remove}, {previous:next, append, remove},
    {previous:next, remove:{...remove, text:append.text}}, {previous, remove:{snapshotId:prior.snapshotId}}]) {
    assert.deepEqual(read(request), {status:"invalid"});
  }
}

// A review belongs to the selected copy and the exact receiver document.
{
  const a = {kind:"file-text", snapshotId:"a".repeat(36), text:"Same text"};
  const b = {...a, snapshotId:"b".repeat(36)};
  const frame = {items:[], fileSnapshots:[a,b], fileSnapshotEpoch:"epoch"};
  const begin = "board-file-remove", confirm = begin + "-confirm", cancel = begin + "-cancel";
  const id = b.snapshotId;
  const review = {action:"review_shared_text_removal", id, epoch:"epoch"};
  const pending = {...frame, fileSnapshotRemoval:{id, token:"first"}};
  await board.load({...frame, fileSnapshots:[a,a], fileSnapshotFocus:a.snapshotId});
  assert.equal(board.visible(begin), false, "a duplicate ID cannot pick a unique copy");
  await board.load({...frame, fileSnapshotFocus:id});
  const text = board.node("board-file-share-text")[0];
  await board.click(begin, review);
  await board.load(pending);
  const first = board.node(confirm)[0];
  assert.equal(board.node("board-file-share-text")[0], text, "review preserves the selected text");
  await board.click(cancel, {action:"cancel_shared_text_removal", id, token:"first"});
  assert.equal(board.visible(confirm), false, "cancel consumes its approval before the host echo");
  await board.click(confirm, null, first);
  await board.load(frame);
  await board.click(begin, review);
  await board.load(pending);
  const close = board.node(confirm)[0];
  await board.click("board-file-share-close");
  await board.click("board-file-share-" + id);
  await board.click(confirm, null, close);
  assert.equal(board.visible(confirm), false, "reopening a row cannot replay its previous approval");
  await board.click(begin, review);
  await board.load(pending);
  assert.equal(board.visible(confirm), false, "a review needs a fresh host token");
  const fresh = {...frame, fileSnapshotRemoval:{id, token:"fresh"}};
  await board.load(fresh);
  const held = board.node(confirm)[0];
  board.queue({...fresh, fileSnapshotEpoch:"next"});
  await board.click(confirm, null, held);
  assert.equal(board.visible(confirm), false, "a new receiver revision withdraws the old confirmation");
  await board.load(frame);
  await board.click(begin, review);
  await board.load(fresh);
  const original = board.node(confirm)[0];
  board.queue({...fresh, fileSnapshots:[a,{...b, text:"Replacement"}]});
  await board.click(confirm, null, original);
  assert.equal(board.visible("board-file-share-text"), false);
  await board.load({...frame, fileSnapshotFocus:id});
  await board.click(begin, review);
  await board.load(fresh);
  await board.click(confirm, {action:"confirm_shared_text_removal", id, token:"fresh"});
  assert.equal(board.visible(confirm), false, "confirm consumes its approval before the host echo");
  await board.load({items:[], fileSnapshots:[], fileSnapshotRemovalStatus:"removed"});
  assert.match(board.text(board.node("board-file-remove-status")[0]), /original file is unchanged/);
  assert.equal(board.visible("board-file-shares"), false);
}
// An image and a history item may have the same ID in distinct receiver stores.
assert.deepEqual(board.message("board_item_protocol"), {version:1, remove:true});
{
  const index = (value: unknown) => board.message("board_image_index", value);
  const ids = Array.from({length:32}, (_, i) => "00000000-0000-4000-8000-" + (i + 1).toString().padStart(12, "0"));
  const fresh = "00000000-0000-4000-8000-000000000033";
  assert.deepEqual(index({ids}), {status:"ready", ids});
  assert.deepEqual(index({ids, append:fresh}), {status:"full"});
  const keep = ids.filter(id => id !== ids[12]);
  assert.deepEqual(index({ids, remove:ids[12]}), {status:"removed", ids:keep});
  assert.deepEqual(index({ids:keep, append:fresh}), {status:"received", ids:[...keep, fresh]});
  assert.deepEqual(index({ids:[fresh], remove:fresh}), {status:"removed", ids:[]});
  for (const invalid of [{ids:[fresh, fresh]}, {ids:[fresh], append:fresh},
    {ids, remove:fresh}, {ids:keep, append:fresh, remove:ids[0]}, {ids:["path/preview.png"]}]) {
    assert.deepEqual(index(invalid), {status:"invalid"});
  }
}
for (const kind of ["image-item", "history-text"] as const) {
  const id = "00000000-0000-4000-8000-000000000001";
  const ref = {kind, id};
  const lists = {items:[], boardImages:[id], boardHistory:[id]};
  const opened = {...lists, boardSnapshot:kind === "image-item" ?
    {kind, snapshotId:id, bytes:68,
      preview:"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="} :
    {kind, snapshotId:id, text:"One note", source:{sourceId:"history", itemId:id, objectVersion:"1",
      ownerId:"Receiver", state:"saved", capturedAt:1}}};
  await board.load(lists);
  await board.click("board-snapshot-" + kind + "-" + id, {action:"board_open_snapshot", ...ref});
  await board.load(opened);
  assert.equal(board.visible("board-item-remove"), false);
  await board.click("board-close-snapshot", {action:"board_close_snapshot"});
  const ready = {...opened, boardItemEpoch:"open"};
  const approval = {...ready, boardItemRemoval:{...ref,token:"once"}};
  const start = {action:"review_board_item_removal", ...ref, epoch:"open"};
  await board.load(ready);
  await board.click("board-item-remove", start);
  await board.load(approval);
  const beforeFailure = board.node("board-item-remove-confirm")[0];
  const preview = kind === "image-item" ? "board-shared-image" : "board-shared-history-text";
  const displayed = board.node(preview)[0];
  await board.load({...ready, boardListErrors:{[kind]:"failed"}});
  assert.equal(board.node(preview)[0], displayed);
  assert.ok(board.visible("board-shared-item-error"));
  assert.equal(board.visible("board-item-remove"), false);
  await board.click("board-item-remove-confirm", null, beforeFailure);
  await board.load({...ready, boardItemRemovalStatus:"failed"});
  assert.equal(board.node(preview)[0], displayed);
  assert.ok(board.visible("board-item-remove"));
  for (const status of ["denied", "missing", "changed"]) {
    await board.load({...approval, boardItemRemovalStatus:status});
    assert.equal(board.visible(preview), false);
    assert.equal(board.visible("board-item-remove-confirm"), false);
    assert.ok(board.visible("board-item-remove-status"));
  }
  await board.load(ready);
  await board.click("board-item-remove", start);
  await board.load({...approval, boardItemRemoval:{id, token:"once",
    kind:kind === "image-item" ? "history-text" : "image-item"}});
  assert.equal(board.visible("board-item-remove-confirm"), false);
  await board.load(approval);
  const close = board.node("board-close-snapshot")[0];
  const held = board.node("board-item-remove-confirm")[0];
  board.queue({...approval, boardItemEpoch:"reopened"});
  await board.click("board-item-remove-confirm", null, held);
  await board.click("board-close-snapshot", null, close);
  await board.load(ready);
  await board.click("board-item-remove", start);
  await board.load(approval);
  await board.click("board-item-remove-cancel", {action:"cancel_board_item_removal", ...ref, token:"once"});
  await board.load(ready);
  await board.click("board-item-remove", start);
  await board.load(approval);
  await board.click("board-item-remove-confirm", {action:"confirm_board_item_removal", ...ref, token:"once"});
  await board.load({...lists, boardItemRemovalStatus:"removed"});
  assert.match(board.text(board.node("board-item-remove-status")[0]), /source is unchanged/);
  assert.equal(board.visible("board-close-snapshot"), false);
}
await board.load({items: entries});
const oldTitle = board.node("board-title")[0];
assert.equal(board.node("board-title")[1].attrs.get("selectable"), true);
assert.equal(board.text(oldTitle), first.slice(0, 16) + " · " + title);
await board.click("board-next");
const currentTitle = board.node("board-title")[0];
assert.notEqual(currentTitle, oldTitle);
assert.equal(board.has(oldTitle), false, "changing references must retire the old title owner");
assert.equal(board.text(currentTitle), second.slice(0, 16) + " · " + title);
assert.equal(board.node("board-title")[1].attrs.get("selectable"), true);
await board.click("save-as", {action: "save_as", id: second});
await board.load({items: entries});
assert.equal(board.node("board-title")[0], currentTitle, "an unchanged echo preserves normal selection");
// A denied page must retire the selectable title, even with cached rows.
await board.load({items: entries, storageDenied: true});
const notice = board.node("board-unavailable")[0];
assert.equal(board.has(currentTitle), false);
assert.ok(!board.text(board.node("board")[0]).includes(title), "no cached title remains on the denied page");
await board.load({items: entries});
const restoredTitle = board.node("board-title")[0];
assert.equal(board.has(notice), false);
assert.notEqual(restoredTitle, currentTitle);
assert.equal(board.text(restoredTitle), second.slice(0, 16) + " · " + title);
await board.load({items: [entries[0], {...entries[1], canRead: false}]});
assert.equal(board.node("board-title")[1].attrs.get("selectable"), false);
console.log("Board title ownership, namesake reference switch and read availability passed (compiled App)");

// Legacy hosts identify title controls by slot. A delayed click must not
// pick the namesake now occupying that slot or follow the original elsewhere.
const third = {id: "c".repeat(64), title, canRead: true, canSave: true};
for (const queued of [false, true]) {
  const picker = app("staging-board");
  await picker.load({items: [...entries, third]});
  await picker.click("board-titles");
  const oldRow = picker.node("board-pick-1")[0];
  const reordered = {items: [entries[0], third, entries[1]]};
  if (queued) picker.queue(reordered);
  else await picker.load(reordered);
  await picker.click("board-pick-1", null, oldRow);
  assert.equal(picker.text(picker.node("board-title")[0]), first.slice(0, 16) + " · " + title);
  await picker.click("save-as", {action: "save_as", id: first});
  const currentRow = picker.node("board-pick-1")[0];
  assert.notEqual(currentRow, oldRow);
  picker.queue(reordered);
  await picker.click("board-pick-1", null, currentRow);
  await picker.click("save-as", {action: "save_as", id: third.id});
}

const pending = app("staging-board");
await pending.load({items: entries});
const reader = pending.node("board-read")[0];
const save = pending.node("save-as")[0];
pending.queue({items: entries.map(entry => ({...entry, canSave: false}))});
await pending.click("save-as", null, save);
await pending.click("board-read", {action: "read_collected", id: first}, reader);
pending.queue({items: entries});
await pending.click("save-as", null, save);
await pending.click("save-as", {action: "save_as", id: first});
await pending.click("board-next");
const retry = pending.node("board-last-request")[0];
pending.queue({items: [{...entries[0], canSave: false}, entries[1]]});
await pending.click("board-last-request", null, retry);
await pending.click("board-read", {action: "read_collected", id: second});
await pending.load({items: entries});
await pending.click("board-last-request");
await pending.click("board-read", {action: "read_collected", id: first});
const restoredSave = pending.node("save-as")[0];
pending.queue({items: entries, storageDenied: true});
await pending.click("save-as", null, restoredSave);

// A retry is valid only while Board still offers to read the collection again.
const unavailable = {items: [], unavailable: true};
for (const next of [
  {items: entries},
  {...unavailable, storageDenied: true},
  {...unavailable, displayError: "This collection is too large to display at once."},
]) {
  await pending.load(unavailable);
  const held = pending.node("board-retry")[0];
  pending.queue(next);
  await pending.click("board-retry", null, held);
  assert.equal(pending.has(held), false);
}
await pending.load(unavailable);
const retryNode = pending.node("board-retry")[0];
pending.queue(unavailable);
await pending.click("board-retry", {action: "retry_board"}, retryNode);

// An article and an excerpt enter Files through Host state fixtures.
// The App test covers receipt and list rendering; actual saves use the Web runner.
const paths = ["Documents/article-" + first.slice(0, 16) + ".txt",
  "Documents/excerpt-" + second.slice(0, 16) + ".txt"];
const [firstPath, selectedPath] = paths;
assert.ok(typeof firstPath === "string" && typeof selectedPath === "string");
const files = app("file-manager");
const saved = {files: paths, receipt: {status: "saved", file: selectedPath, bytes: 24, sha256: second}};
await files.load(saved);
assert.equal(JSON.parse(String(files.node("file-receipt")[1].attrs.get("value"))).file, selectedPath);
let owner = files.node("file-list")[0];
assert.equal(files.text(owner), paths.join("\n"));
assert.equal(files.node("file-list")[1].attrs.get("selectable"), true);
await files.load(saved);
assert.equal(files.node("file-list")[0], owner);
await files.click("file-receipt-toggle");
assert.equal(files.text(files.node("file-receipt-path")[0]), selectedPath);
await files.click("file-receipt-locate");
owner = files.node("file-list")[0];
assert.equal(files.text(owner), selectedPath);
assert.equal(files.node("file-search")[1].attrs.get("value"), selectedPath);
await files.input("file-search", selectedPath);
owner = files.node("file-list")[0];
assert.equal(files.text(owner), selectedPath);
assert.equal(files.node("file-list")[1].attrs.get("selectable"), true);
await files.click("file-clear");
owner = files.node("file-list")[0];
await files.click("file-scope-documents");
owner = files.node("file-list")[0];
assert.equal(files.text(owner), paths.join("\n"));
// The full path set is unchanged here; this alone is not a resource switch.
await files.load(saved);
assert.equal(files.node("file-list")[0], owner, "stable Documents context preserves normal selection");
await files.input("file-search", first.slice(0, 16));
assert.equal(files.text(files.node("file-list")[0]), firstPath);
await files.input("file-search", second.slice(0, 16));
owner = files.node("file-list")[0];
assert.equal(files.text(owner), selectedPath, "switching actual paths must show only the current file");
assert.equal(files.text(owner).includes(firstPath), false);
assert.equal(files.node("file-list")[1].attrs.get("selectable"), true);
await files.load({...saved, receipt: {status: "conflict", file: selectedPath}});
assert.equal(files.node("file-list")[0], owner, "unrelated receipt updates must not interrupt normal selection");
await files.input("file-search", "does-not-exist");
assert.equal(files.node("file-list")[1].attrs.get("selectable"), false);
await files.click("file-clear");
assert.equal(files.node("file-list")[1].attrs.get("selectable"), true);
await files.load({...saved, listError: "Library unavailable (isolated fixture)"});
assert.equal(files.node("file-list")[1].attrs.get("selectable"), false);
await files.load(saved);
assert.equal(files.node("file-list")[1].attrs.get("selectable"), true);
assert.equal(files.text(files.node("file-list")[0]), paths.join("\n"));
const archivePath = selectedPath.replace("Documents/", "Archive/");
await files.load({files: [archivePath], receipt: {...saved.receipt, file: archivePath}});
assert.equal(JSON.parse(String(files.node("file-receipt")[1].attrs.get("value"))).file, archivePath);
for (const file of [
  "/" + selectedPath,
  selectedPath.replace("Documents/", "Documents/private/"),
  selectedPath.replace("Documents/", "Imports/"),
  selectedPath.replace(".txt", ".md"),
  selectedPath.replace(/([a-f0-9])\.txt$/, ".txt"),
]) {
  await files.load({files: [], receipt: {...saved.receipt, file}});
  assert.equal(JSON.parse(String(files.node("file-receipt")[1].attrs.get("value"))).file, undefined);
}
console.log("Files actual path filtering, empty/error states and stable selection availability passed (compiled App, no selection-buffer or OS clipboard claim)");

// A held cancel can follow one chooser, never a later one or an active copy.
{
  const pending = {files: paths, importCancelId:"first"};
  await files.load(pending);
  const cancel = files.node("files-cancel-import")[0];
  files.queue({...pending, importStatus:"Choosing…"});
  await files.click("files-cancel-import", {action:"cancel_import", id:"first"}, cancel);
  files.queue({...pending, importCancelId:"next"});
  await files.click("files-cancel-import", null, cancel);
  const next = files.node("files-cancel-import")[0];
  assert.notEqual(next, cancel);
  await files.click("files-cancel-import", {action:"cancel_import", id:"next"}, next);
  files.queue({files: paths, importStatus:"Verifying…"});
  await files.click("files-cancel-import", null, next);
  assert.equal(files.has(next), false);
  await files.load({files: paths, importPending:true});
  await files.click("files-cancel-import", {action:"cancel_import"});
}

// Changes can arrive before Solid retires the button held by a user.
for (const id of ["save-1", 1]) {
  const waiting = {id, revision: 1, phase: "waiting", preparedBytes: 0, totalBytes: 24};
  const preparing = {...waiting, revision: 2, phase: "preparing", preparedBytes: 12};
  for (const frame of [
    {task: {...preparing, revision: 3, phase: "cancelling"}},
    {task: {...preparing, revision: 3, phase: "verifying", preparedBytes: 24}},
    {task: {...preparing, revision: 3, phase: "finished"}, receipt: {status: "cancelled"}},
    {task: {...waiting, id: typeof id === "string" ? "save-2" : 2}},
  ]) {
    await files.load({files: paths, task: preparing});
    const stop = files.node("save-stop")[0];
    files.queue({files: paths, ...frame});
    await files.click("save-stop", null, stop);
    assert.equal(files.has(stop), false);
    if (frame.task.id !== id) await files.click("save-stop", {action: "stop", id: frame.task.id});
  }
  await files.load({files: paths, task: waiting});
  const stop = files.node("save-stop")[0];
  files.queue({files: paths, task: preparing});
  await files.click("save-stop", {action: "stop", id}, stop);
  assert.equal(files.node("save-stop")[0], stop);
}

{
  const viewed = {...saved, filePreviewEpoch: "preview", fileDownload: "download-a",
    filePreview: {file: selectedPath, text: "Selected text"},
    fileSharing: {generation: 1, blocked: false, selection: "share-a"}};
  await files.load(viewed);
  const body = files.node("file-preview-text")[0];
  const share = files.node("files-share-board-share-a")[0];
  for (const [receipt, expected] of [
    [{status:"received", ordinal:2}, /Open shared text 2/],
    [{status:"full"}, /32 shared texts/],
    [{status:"too-large"}, /256 KiB/],
    [{status:"received", ordinal:0}, /Could not share/],
  ] as const) {
    await files.load({...viewed, fileSharing: {...viewed.fileSharing, receipt}});
    assert.match(files.text(files.node("files-board-sharing-status")[0]), expected);
  }
  await files.load({...viewed, fileSharing: {...viewed.fileSharing, status: "Shared with Board.", shared: "snapshot-a"}});
  const show = files.node("files-open-board-snapshot-a")[0];
  await files.click("files-open-board-snapshot-a", {action: "open_shared_text", id: "snapshot-a"}, show);
  assert.equal(files.node("file-preview-text")[0], body, "a sharing receipt preserves the selected text");
  files.queue({...viewed, fileSharing: {generation: 2, blocked: true}});
  await files.click("files-open-board-snapshot-a", null, show);
  await files.click("files-share-board-share-a", null, share);
  assert.equal(files.has(share), false);
  const close = files.node("file-preview-close")[0];
  files.queue({...viewed, fileDownload: "download-b", fileSharing: {generation: 2, blocked: true}});
  await files.click("file-preview-close", null, close);
  assert.equal(files.has(close), false, "a new approval owns its preview despite matching text and path");
}

{
  const file = "Documents/books/excerpt-123456789abc.md";
  const section = {files:[file, "Archive/books/excerpt-123456789abc.md", "Documents/books/excerpt-123456789ABC.md"],
    filePreviewEpoch:"books"};
  await files.load(section);
  assert.equal(files.visible("file-preview-books:0"), false, "the provider must offer Markdown reads");
  const web = {...section, fileMarkdownPreview:true};
  await files.load(web);
  assert.equal(files.visible("file-preview-books:1"), false);
  assert.equal(files.visible("file-preview-books:2"), false);
  await files.click("file-preview-books:0", {action:"preview_home_export", id:"books:0"});
  const shown = {...web, filePreview:{file, text:"Saved"}, fileDownload:"book-a"};
  await files.load(shown);
  const held = files.node("files-download-book-a")[0];
  await files.click("files-download-book-a", {action:"download_home_preview", id:"book-a"});
  files.queue({...shown, fileDownload:"book-b"});
  await files.click("files-download-book-a", null, held);
  assert.equal(files.has(held), false);
}

{
  const file = "Documents/images/image-0123456789abcdef.png";
  const listing = {files:[file, "Archive/images/image-0123456789abcdef.png"], filePreviewEpoch:"png"};
  await files.load(listing);
  assert.equal(files.visible("file-preview-png:0"), false);
  const web = {...listing, filePngPreview:true};
  await files.load(web);
  assert.equal(files.visible("file-preview-png:1"), false);
  await files.click("file-preview-png:0", {action:"preview_home_export", id:"png:0"});
  await files.load({...web, filePreviewCancelId:"one"});
  await files.click("file-preview-close-one", {action:"close_home_preview", id:"one"});
  const shown = {...web, filePreview:{file, text:"", image:"data:image/png;base64,AAAA", closeId:"two"},
    fileDownload:"approved", fileSharing:{blocked:false, generation:1, selection:"unrelated"}};
  await files.load(shown);
  assert.equal(files.visible("files-share-board-unrelated"), false);
  assert.equal(files.visible("file-preview-image"), true);
  const old = files.node("file-preview-close-two")[0];
  await files.click("files-download-approved", {action:"download_home_preview", id:"approved"});
  files.queue({...shown, filePreview:{...shown.filePreview, closeId:"three"}, fileDownload:"renewed"});
  await files.click("file-preview-close-two", null, old);
  await files.click("file-preview-close-three", {action:"close_home_preview", id:"three"});
}

const preview = "file-preview-epoch:1";
const library = {...saved, filePreviewEpoch: "epoch"};
await files.load(library);
const heldPreview = files.node(preview)[0];
await files.load({...library, filePreviewStatus: "Ready"});
assert.equal(files.node(preview)[0], heldPreview, "the same Home listing keeps its preview buttons");
await files.click(preview, {action: "preview_home_export", id: "epoch:1"}, heldPreview);
files.queue({files: [selectedPath, firstPath], filePreviewEpoch: "new"});
await files.click(preview, null, heldPreview);
assert.equal(files.has(heldPreview), false);
await files.click("file-preview-new:1", {action: "preview_home_export", id: "new:1"});

// Clearing a filter can hide every preview control without changing the listing epoch.
const documents = Array.from({length: 32}, (_, index) =>
  "Documents/article-" + index.toString(16).padStart(16, "0") + ".txt");
await files.load({files: [...documents, archivePath], filePreviewEpoch: "many"});
await files.click("file-scope-documents");
const last = "file-preview-many:31";
const boundary = files.node(last)[0];
files.press("file-clear");
await files.click(last, null, boundary);
assert.equal(files.has(boundary), false);
await files.click("file-scope-documents");
await files.click(last, {action: "preview_home_export", id: "many:31"});
