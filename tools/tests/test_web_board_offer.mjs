// Spec: docs/product/features/FTR-ECO-003-article-save.md. Web Host and Shell mutations.
import assert from "node:assert/strict";
import {mkdtempSync, readFileSync, rmSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";
import vm from "node:vm";
import {buildApplication} from "../app-build.mjs";
import {BoardList} from "../../apps/foundation/board-list.ts";
import {changeBoardDocument} from "../../apps/foundation/board-document.ts";
import {BuiltinAccess} from "../../platforms/web/cavetto-builtin-access.js";

const source = readFileSync("platforms/web/cavetto-foundation.js", "utf8");
function functions(start, end) {
  const from = source.indexOf("  " + start);
  const to = source.indexOf("  " + end, from);
  assert.ok(from >= 0 && to > from);
  return source.slice(from, to);
}
const first = "a".repeat(64);
const last = "b".repeat(64);
const board = [first, last];
const articles = board.map(id => ({id, title: "Project log"}));
let document = {version: 2, entries: board.map(id => ({kind: "article", id}))};
const model = new BoardList();
// Use the actual Web authorization generations with isolated, in-memory storage.
const roles = ["shell", "feed-reader", "staging-board", "file-manager"];
const actors = Object.fromEntries(roles.map(role => [role, {}]));
const identities = Object.fromEntries(roles.map(role => [role, {
  role, artifact: role + ":release", digest: "a".repeat(64), integrity: "sha256-" + "A".repeat(43) + "=",
}]));
let policy;
const builtinAccess = new BuiltinAccess({
  read: async () => structuredClone(policy),
  async transact(expected, next, guard) {
    assert.deepEqual(expected, policy);
    assert.ok(guard());
    policy = structuredClone(next);
  },
}, () => ({trusted: true, scope: "apps", actors, identities}));
await builtinAccess.initialize();
const scope = {
  performance, board, boardUnavailable: false, picker: null, receipt: null, snapshot: null,
  task: null, importTask: null, remote: null, active: 2, status: "", builtinAccess, FOLDERS: {documents: "Documents"},
  importStatus: "", recentImport: null, importExtensions: [], fileManagerNames: () => [],
  // Mirror the host's initial Files storage summary and unbound file preview.
  filesStorage: undefined, filesStorageError: undefined,
  filesRead: undefined, filesFrame: undefined,
  entries: new Map(articles.map(reader => [reader.id, {reader}])),
  boardDocumentOperation: (current, change) => JSON.parse(changeBoardDocument(JSON.stringify(current), change)),
  library: {
    list: async () => [], stats: async () => ({}), read: async () => document,
    compareAndStore: async (_, current, next) => { assert.equal(current, document); document = next; },
  },
  boardSaved: document, boardEntries: document.entries, boardExcerpt: null,
};
vm.runInNewContext('"use strict";\n' +
  functions("async function changeBoard(", "async function boardPageContext(") +
  functions("async function providerPayload(", "async function saveHome(") +
  functions("function cancel(", "async function applyImages("), scope);

// A delayed request cannot save changed content under the original reference.
const originalEntry = scope.entries.get(first);
scope.entries.delete(first);
await scope.apply(2, {action: "save_as", id: first});
assert.equal(scope.status, "Source changed or missing. Reopen the article in Reader.");
assert.equal(scope.picker, null);
assert.equal(scope.task, null);
assert.equal(scope.receipt, null);
await checkShellRejection(scope.status);
scope.entries.set(first, originalEntry);

// Pass the rejected request through Web publish and the compiled Shell. Only
// the other surfaces and their platform services are absent from this test.
async function checkShellRejection(status) {
  const folder = mkdtempSync(join(tmpdir(), "board-shell-"));
  try {
    const output = join(folder, "shell.js");
    await buildApplication({entry:"apps/foundation/shell.tsx", output,
      artifactId:"shell:release", framework:"shell", profile:"release"});
    const ops = [];
    const shell = {console, setTimeout, clearTimeout, queueMicrotask,
      cavettoEmit: batch => ops.push(...JSON.parse(batch))};
    vm.runInNewContext(readFileSync(output, "utf8"), shell);
    const host = {
      status, active:2, skin:"columns", section:"home", VALID_SKINS:new Set(["columns"]),
      NAMES:roles, vms:[{initial:{}, nodes:0}, {}, {nodes:0}], manifests:[{}],
      observe() {}, stopped:() => false, companionFor:() => null,
      boardEditing:null, player:{stop() {}}, filesFrame:null, imagesVisible:() => false,
      imageSharing:null, providerPayload:() => null, liveFilesBoard:() => false,
      boardItemProjection:payload => payload, failedProviders:() => [], recent:[],
      shellFor:() => "shell", workspace:false, changes:[], revision:0,
      videoCatalog:null, lastOfferFrame:null, library:{},
      async state(index, value) {
        assert.equal(index, 0);
        shell.__cavettoReceive({type:"state", value});
        await shell.__cavettoTick();
      },
    };
    vm.runInNewContext(functions("async function publish(layout", "function cancel("), host);
    await host.publish();
    const label = ops.find(([op,, key, value]) =>
      op === "attr" && key === "id" && value === "shell-status")[1];
    const text = ops.find(([op, parent]) => op === "insert" && parent === label)[2];
    assert.deepEqual(ops.findLast(([op, id]) => op === "text" && id === text),
      ["text", text, "Source changed or missing. Reopen the article in Reader."]);
  } finally {
    rmSync(folder, {recursive:true, force:true});
  }
}

async function save(id) {
  scope.boardView = model.project(document, {
    context: {articles, canSave: true, readableExcerpts: []}, intent: {kind: "refresh", focus: id},
  }, "test");
  await scope.apply(2, {action: "save_as", id});
  assert.equal(scope.picker.id, id);
  return (await scope.providerPayload(3)).picker;
}
await save(first);
const expired = scope.picker.sourceLease;
await builtinAccess.revoke("save", actors.shell);
await builtinAccess.review("save", actors.shell);
await builtinAccess.confirm("save", actors.shell);
assert.equal(builtinAccess.allowed("save"), true);
assert.equal(builtinAccess.valid(expired), false);
await scope.apply(3, {action: "documents"});
assert.equal(scope.receipt.status, "failed");
assert.equal(scope.picker, null);
assert.equal(scope.task, null);

// A mismatched projection cannot supply an arbitrary Files confirmation title.
scope.boardView.selected.title = first.slice(0, 16) + " · Other content";
await scope.apply(2, {action: "save_as", id: first});
assert.equal((await scope.providerPayload(3)).picker, "Project log");
const before = await save(first);
const original = scope.picker;
const after = await save(last);
assert.notEqual(scope.picker.sourceLease, original.sourceLease);
assert.notEqual(before, after, "Files must identify the selected namesake");
assert.equal(after, last.slice(0, 16) + " · Project log");
assert.equal(scope.entries.get(last).reader.title, "Project log");
await scope.apply(2, {action: "remove", id: first});
assert.equal((await scope.providerPayload(3)).picker, after);
await scope.apply(2, {action: "remove", id: last});
assert.equal(scope.picker, null);
assert.equal(scope.receipt.status, "cancelled");
await assert.rejects(scope.apply(3, {action: "documents"}), /Operation denied/);
assert.equal(scope.task, null);
