// Spec: docs/product/features/FTR-ECO-003-article-save.md. Web Host and Shell mutations.
import assert from "node:assert/strict";
import {mkdtempSync, readFileSync, rmSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";
import vm from "node:vm";
import {crc32, deflateSync} from "node:zlib";
import {buildApplication} from "../app-build.mjs";
import {BoardList} from "../../apps/foundation/board-list.ts";
import {changeBoardDocument} from "../../apps/foundation/board-document.ts";
import {BuiltinAccess} from "../../platforms/web/cavetto-builtin-access.js";
import {filesBoardMessage, prepareBoardRemoval, prepareBoardShare, readBoardFiles} from "../../platforms/web/cavetto-files-sharing.ts";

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
  readDenials: async () => undefined,
  async transact(expected, next, guard) {
    assert.deepEqual(expected, policy);
    assert.ok(guard());
    policy = structuredClone(next);
  },
}, () => ({trusted: true, scope: "apps", actors, identities}));
await builtinAccess.initialize();

// A refresh reminder belongs to this page and this exact local save. The
// ordinary Activity selection remains empty until the user chooses the row.
{
  const state = structuredClone(policy);
  let denied = [];
  const access = new BuiltinAccess({
    read:async () => structuredClone(state),
    readDenials:async () => ({version:1, denied}),
  }, () => ({trusted:true, scope:"activity", actors, identities}));
  await access.initialize();
  const activity = {nonce:crypto.randomUUID(), generation:state.rules.save.generation};
  const board = identities["staging-board"].digest, files = identities["file-manager"].digest;
  assert.equal(await access.reviewSaveAllowed(activity.generation, last, files), false);
  assert.equal(await access.reviewSaveAllowed(activity.generation, board, last), false);
  assert.equal(await builtinAccess.reviewSaveAllowed(activity.generation, board, files), false,
    "a freshly created generation zero is not a policy read from the prior page");
  const file = "Documents/article-" + first.slice(0, 16) + ".txt";
  const result = {status:"saved", file, sha256:first, bytes:12};
  const journal = {folder:"Documents", sha256:first, bytes:12, activity, result};
  const history = {state:null, replaceState(value) { this.state = structuredClone(value); }};
  const window = new EventTarget();
  const host = vm.createContext({
    crypto, history, self:window, top:window, window, isSecureContext:true,
    navigation:{currentEntry:{key:"first-page"}}, performance:{getEntriesByType:() => [{type:"reload"}]},
    library:{read:async () => structuredClone(journal), contents:async () => new ArrayBuffer(12)},
    FOLDERS:{documents:"Documents"}, LAST_SAVE:"last-save.json", digest:async () => first,
    builtinAccess:access, stopped:() => false, profile:"release", resources:{open() {}}, boot:{},
    closed:false, task:null, picker:null, workspace:true, section:"home", sections:["home","activity"],
    active:4, boardEditing:null, theme:"dark", prefsError:false, packageReview:null, vms:[{initial:{}}], revision:0,
  });
  const from = source.indexOf("const localRecovery =");
  const to = source.indexOf("function startSave(", from);
  assert.ok(from >= 0 && to > from);
  vm.runInContext(source.slice(from, to), host);
  host.activityReminder().remember({...activity, board, files});
  const marker = structuredClone(history.state);
  assert.deepEqual(marker, {cavettoUnread:{entry:"first-page", ...activity, board, files}});
  host.navigation.currentEntry.key = "another-page";
  assert.equal(host.activityReminder().pending, undefined);
  host.navigation.currentEntry.key = "first-page";
  host.receipt = await host.lastSave(host.library, null);
  vm.runInContext(functions("let historySequence = 0", "let active = 1, picker") +
    functions("function observe()", "function homePayload(") +
    functions("function changeSection(", "async function applyImages("), host);
  assert.equal(history.state, null);
  await host.apply(0, {action:"workspace", section:"activity"});
  const projection = () => structuredClone(host.projection([], "shell", {}));
  const {id, revision} = projection().tasks[0];
  assert.deepEqual(projection().activityWatch, {selected:null, updated:false, error:false, review:id});
  assert.ok(!JSON.stringify(projection()).includes(activity.nonce));
  const eligible = async () => host.canReviewUpdate(await host.checkLocalCopy());
  denied = ["save"];
  assert.equal(await eligible(), false);
  denied = [];
  journal.activity = {...activity, nonce:crypto.randomUUID()};
  assert.equal(await eligible(), false, "a different save can have the same file and digest");
  journal.activity = activity;
  journal.result = {status:"unknown"};
  const recovered = await host.lastSave(host.library, null);
  assert.equal(recovered.status, "recovered");
  assert.equal(await host.canReviewUpdate(recovered), false);
  journal.result = result;
  assert.equal(await eligible(), true);
  assert.equal(host.followActivity(0, [{event_type:"click", phase:"target", public_id:"activity-follow-" + id}],
    {action:"follow_activity_task", id, revision}), true);
  assert.deepEqual(projection().activityWatch, {selected:id, updated:true, error:false});
  assert.equal(await eligible(), false);
  host.changeSection("home");
  await host.apply(0, {action:"workspace", section:"activity"});
  assert.deepEqual(projection().activityWatch, {selected:id, updated:false, error:false});

  // A live completion belongs to this page. Drive the static site's real
  // receipt adapter with independent scene and application revisions.
  const site = readFileSync("platforms/web/site/application.js", "utf8");
  const begin = site.indexOf("function visibleTogether(");
  const end = site.indexOf("export async function launch(", begin);
  assert.ok(begin >= 0 && end > begin);
  vm.runInContext(site.slice(begin, end), host);
  const canvas = {isConnected:true, getBoundingClientRect:() => ({left:0, top:0, width:800, height:600})};
  const frames = [];
  const row = (id, y, children = []) => ({id, states:{visible:true}, children,
    bounds:{coordinateSpace:"window-logical", x:10, y, width:180, height:24}});
  const root = row("workspace-activity", 0);
  root.bounds = {...root.bounds, x:0, width:800, height:600};
  const snap = {ok:true, generation:1, sceneRevision:29, frameSeq:10, editPending:false, gcp:{root}};
  window.visualViewport = {offsetLeft:0, offsetTop:0, width:800, height:600};
  Object.assign(host, {
    document:{visibilityState:"visible", hasFocus:() => true, elementFromPoint:() => canvas, querySelector:() => null},
    innerWidth:800, innerHeight:600, importChanged:false, snapshot:null, tag:{...activity, board, files},
    requestAnimationFrame:fn => frames.push(fn), cavetto_web_snapshot:() => JSON.stringify(snap),
  });
  const paint = host.paintReceipt(new AbortController().signal, 1, () => canvas);
  host.resources.whenPainted = paint.whenPainted;
  async function returnToUpdate() {
    host.task = {snapshot:{revision:1, phase:"waiting", totalBytes:12}};
    host.archiveLastTask();
    host.observe();
    const next = projection().tasks[0];
    const button = "activity-follow-" + next.id;
    assert.equal(host.followActivity(0, [{event_type:"click", phase:"target", public_id:button}],
      {action:"follow_activity_task", id:next.id, revision:1}), true);
    host.changeSection("home");
    host.task.snapshot = {revision:2, phase:"finished"};
    host.task.result = {...result};
    vm.runInContext("confirmedLocal.set(task.result, tag)", host);
    host.observe();
    assert.deepEqual(history.state, marker);
    await host.apply(0, {action:"workspace", section:"activity"});
    root.children = [row("activity-watch-update", 60), row("row", 100, [row(button, 100)])];
    return {surfaces:[[[["attr", 1, "id", button]]]]};
  }
  function submit(packet, committed = packet) {
    const view = projection();
    host.revision = view.revision;
    host.confirmActivityPaint(packet, view);
    paint.committed(committed, JSON.stringify({ok:true, sceneRevision:29}));
    paint.drawn(9, 29, true);
    paint.drawn(10, 29, true);
  }
  const packet = await returnToUpdate();
  submit({surfaces:[[]]}); // The status alone survived the filter.
  submit(packet, structuredClone(packet));
  assert.equal(frames.length, 0);
  for (const change of [{generation:2}, {sceneRevision:30}, {frameSeq:11}, {editPending:true}]) {
    submit(packet);
    const prior = {...snap};
    Object.assign(snap, change);
    frames.shift()();
    Object.assign(snap, prior);
    assert.deepEqual(history.state, marker);
  }
  submit(packet);
  root.children[1].bounds.y = 0; // A clipped row can still expose its button.
  frames.shift()();
  assert.deepEqual(history.state, marker);
  root.children[1].bounds.y = 100;
  window.visualViewport.width = 170;
  submit(packet);
  frames.shift()();
  assert.deepEqual(history.state, marker, "zoom hides the row edge but not its center");
  window.visualViewport.width = 800;
  submit(packet);
  assert.equal(frames.length, 1);
  frames.shift()();
  assert.equal(history.state, null);
  assert.equal(projection().activityWatch.updated, true);
  assert.equal(host.activityReminder().pending, undefined);

  const missed = await returnToUpdate();
  submit(missed);
  host.changeSection("home");
  frames.shift()();
  assert.deepEqual(history.state, marker, "a late draw after leaving cannot acknowledge the notice");
  assert.deepEqual(structuredClone(host.activityReminder().pending), marker.cavettoUnread);
  await host.apply(0, {action:"workspace", section:"activity"});
  submit(await returnToUpdate());
  journal.activity = {...activity, nonce:crypto.randomUUID()};
  await host.checkLocalCopy();
  frames.shift()();
  assert.deepEqual(history.state, marker, "a late draw cannot acknowledge a replaced publication");
  submit(await returnToUpdate());
  assert.equal(frames.length, 0, "matching bytes from a different publication cannot confirm the original notice");
  assert.deepEqual(history.state, marker);
}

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
      boardEditing:null, openBoardSnapshot:undefined, player:{stop() {}}, filesFrame:null, imagesVisible:() => false,
      imageSharing:null, providerPayload:() => null, liveBoardCopies:() => false,
      boardItemProjection:payload => payload, failedProviders:() => [], recent:[],
      currentShell:"shell", shellFor:() => "shell", workspace:false, changes:[], revision:0,
      videoCatalog:null, lastOfferFrame:null, library:{},
      filesDownload:undefined, retireRemoval() {},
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
    await checkAppsRemount(host);
    await checkSavedDeck(host);
  } finally {
    rmSync(folder, {recursive:true, force:true});
  }
}

// Recovery is possible only after every provider delivered its first state.
// A stopped Worker, even one with an old error label, is not a slot failure.
async function checkSavedDeck(base) {
  const slots = new Map([
    ["no-slot", "missing surface slot"], ["occupied", "surface slot is occupied"],
    ["no-root", "missing shell root"], ["base", "missing surface slot"],
    ["cancel-load", "missing surface slot"], ["cancel-page", "missing surface slot"],
    ["late-sibling", "missing surface slot"], ["sibling-open", "missing surface slot"],
  ]);
  for (const fault of ["healthy", "stopped", "cancel-turn", "throw", "legacy-code",
                       "denied", "transport", "sibling", "provider-root", ...slots.keys()]) {
    const delivered = [], closed = [], opened = [];
    const deck = new AbortController(), page = new AbortController(), home = new AbortController();
    const terminal = Error("Home Worker exited after its reply");
    if (fault === "stopped") deck.abort();
    function actor(name) {
      const life = name === "shell-deck" ? deck : name === "home" ? home : new AbortController();
      return {
        signal:life.signal, initial:{batches:[[name + "-initial"]], engine:"engine"}, nodes:1,
        close() { closed.push(name); life.abort(); },
        dispatch({message}) {
          delivered.push(name);
          if (name === "shell-deck") {
            if (fault === "denied") throw Object.assign(Error("Access denied"), {name:"NotAllowedError"});
            if (fault === "transport") throw Error("Host write failed");
            if (fault === "cancel-turn") life.abort();
            if (fault === "throw") throw Error("Deck unavailable");
            if (fault === "legacy-code") {
              throw Object.assign(Error("Unclassified Worker failure"), {code:"APPLICATION_TURN_FAILED"});
            }
          }
          if (name === "home" && fault === "sibling") throw Error("Home state failed");
          if (name === "shell") {
            if (fault === "base") throw Error("Standard Shell failed");
            assert.equal(message.value.skin, "deck");
            assert.equal(message.value.workspace.shell, name);
          }
          const result = {revision:1, nodes:2, batches:[[name + "-state"]]};
          if (name === "board" && fault === "late-sibling") {
            // Home has replied successfully by the time Board returns.
            return Promise.resolve().then(() => { home.abort(terminal); return result; });
          }
          return result;
        },
      };
    }
    const vms = ["shell-deck", "reader", "board", "files", "home"].map(actor);
    const standard = {manifest:JSON.stringify({artifact_id:"shell:release"})};
    const host = {
      ...base, vms, active:4, status:"Ready", profile:"release", workspace:true, theme:"dark",
      skin:"deck", currentShell:"shell-deck", VALID_SKINS:new Set(["deck"]), NAMES:["","reader","board","files","home"],
      builtinAccess:null, builtinBundles:[{}], manifests:[{}], changes:vms.map(actor => [...actor.initial.batches]),
      companionFor:() => 2, providerPayload:index => ({index}), projection:(_, shell) => ({shell}),
      hasButton:() => true,
      resources:{providerSignal:() => page.signal},
      loadShellBundle(name) {
        assert.equal(name, "shell");
        if (fault === "cancel-load") deck.abort();
        if (fault === "cancel-page") page.abort();
        return standard;
      },
      open(bundle) {
        assert.equal(bundle, standard);
        opened.push(bundle);
        if (fault === "sibling-open") home.abort(terminal);
        return actor("shell");
      },
      validate([packet], reset) {
        assert.equal(reset, true);
        if (fault === "provider-root") throw "invalid candidate scene: missing provider root";
        if (slots.has(fault) && packet.surfaces[0][0][0] === "shell-deck-initial") {
          throw "invalid candidate scene: " + slots.get(fault);
        }
      },
    };
    vm.runInNewContext(functions("function collectBatches(", "const boardVmGenerations=") +
      functions("const stateMessage =", "let readerSaveBusy") +
      functions("function checkDeckBoot(", "function cancel("), host);
    const initial = host.publish("deck", {initialDeck:true});
    if (["stopped", "cancel-turn", "cancel-load"].includes(fault)) {
      await assert.rejects(initial, error => error === deck.signal.reason);
    } else if (fault === "cancel-page") await assert.rejects(initial, error => error === page.signal.reason);
    else if (["late-sibling", "sibling-open"].includes(fault)) await assert.rejects(initial, error => error === terminal);
    else if (fault === "throw") await assert.rejects(initial, /Deck unavailable/);
    else if (fault === "legacy-code") await assert.rejects(initial, /Unclassified Worker failure/);
    else if (fault === "sibling") await assert.rejects(initial, /Home state failed/);
    else if (fault === "denied") await assert.rejects(initial, /Access denied/);
    else if (fault === "transport") await assert.rejects(initial, /Host write failed/);
    else if (fault === "provider-root") await assert.rejects(initial, reason =>
      reason === "invalid candidate scene: missing provider root");
    else if (fault === "base") await assert.rejects(initial, /Standard Shell failed/);
    else {
      const [packet] = (await initial).batches;
      const shell = fault === "healthy" ? "shell-deck" : "shell";
      assert.equal(host.currentShell, shell);
      assert.deepEqual(structuredClone(packet.surfaces[0]), [[shell + "-initial"], [shell + "-state"]]);
      assert.deepEqual(structuredClone(packet.mounts), [{slot:"app-surface",surface:4}, {slot:"aux-surface",surface:2}]);
      assert.equal(packet.replaceShell, undefined);
      if (shell === "shell") assert.equal(host.builtinBundles[0], standard);
    }
    const fallback = ["no-slot", "occupied", "no-root", "base", "sibling-open"].includes(fault);
    assert.equal(opened.length, Number(fallback));
    assert.equal(delivered.includes("shell"), fallback && fault !== "sibling-open");
    assert.deepEqual(closed, fallback ? ["shell-deck"] : []);
    for (const actor of ["shell-deck", "home", "board"]) {
      assert.equal(delivered.filter(name => name === actor).length, fault === "stopped" ? 0 : 1);
    }
    assert.equal(host.skin, "deck");
  }
}

// The candidate does not own Apps while its layout is being validated.
// A saved grant for an older Files release must become revocable after handoff.
async function checkAppsRemount(base) {
  const prior = {initial:{}, nodes:1, close() {}};
  const seen = [];
  let fail = true, wakes = 0, saved = 0;
  const receive = value => {
    seen.push(value.workspace.access.links.find(link => link.capability === "save"));
    return {revision:1, nodes:1, batches:[]};
  };
  const host = {
    ...base, section:"apps", workspace:true, VALID_SKINS:new Set(["columns","rows"]),
    vms:[prior], profile:"release", resources:{}, boot:{}, theme:"dark", prefsError:false,
    packageReview:null, activity:() => [], builtinBundles:[], currentShell:"shell",
    loadShellBundle:async () => ({manifest:"{}"}), validate() {}, hasButton:() => true,
    closed:false, workspaceLifetime:new AbortController(),
    async open() {
      const actor = new AbortController();
      return {initial:{batches:[]}, signal:actor.signal, close:() => actor.abort(),
        dispatch:({message}) => receive(message.value)};
    },
    state:(_, value) => receive(value),
    library:{async store(key) {
      assert.equal(key, "shell.json");
      if (fail) throw Error("Storage full");
      saved++;
    }},
    boardSharingChanged:false, filesPreviewChanged:false, epubImport:null, pollBookScan:() => false,
    opmlTask:null, catalogChanged:false, playbackChanged:false, feedTask:null, readerSite:undefined,
  };
  const releases = {...identities, "file-manager":{...identities["file-manager"], digest:last}};
  host.builtinAccess = new BuiltinAccess({read:async () => structuredClone(policy)},
    () => ({trusted:true, scope:host.section, actors:{...actors, shell:host.vms[0]}, identities:releases}),
    () => wakes++);
  await host.builtinAccess.initialize();
  // The real scheduler derives timer owners from the committed Shell and
  // mounted providers. Keep this fixture's actors through both handoffs.
  vm.runInNewContext(functions("let frameProof, published =", "let recent =") +
    functions("function collectBatches(", "function collect(") +
    functions("async function publish(layout", "function cancel(") +
    functions("function projection(mounted", "function homePayload(") +
    functions("async function poll()", "async function loadShellBundle("), host);
  host.enableTimers(true);
  await host.builtinAccess.review("save", prior);
  wakes = 0;
  await assert.rejects(host.publish("rows"), /Storage full/);
  assert.equal(host.vms[0], prior);
  assert.ok(host.builtinAccess.projection(prior).links.find(link => link.capability === "save").confirming);
  assert.equal(await host.poll(), null);
  assert.equal(wakes, 0);
  fail = false;
  await host.publish("rows");
  host.enableTimers(true);
  assert.equal(seen.at(-1).revokeSaved, false);
  assert.equal(wakes, 1);
  assert.ok(await host.poll(), "the new Apps owner needs its own connection projection");
  assert.equal(seen.at(-1).allowed, false);
  assert.equal(seen.at(-1).revokeSaved, true);
  assert.equal(await host.poll(), null);
  assert.equal(wakes, 1);
  assert.equal(saved, 1);
}

async function save(id) {
  scope.boardView = model.project(document, {
    context: {articles, canSave: true, readableExcerpts: []}, intent: {kind: "refresh", focus: id},
  }, "test");
  await scope.apply(2, {action: "save_as", id});
  assert.equal(scope.picker.id, id);
  return (await scope.providerPayload(3)).picker;
}
// A destination for articles must not receive a Board excerpt or a
// delayed confirmation from the previous article's Files picker.
await save(first);
let claims = 0;
scope.remote = {
  project(candidate, receipt, busy) {
    if (busy) return {};
    const destination = {id:"prior", label:"Site folder"};
    if (candidate) return {remoteOffer:destination};
    return receipt?.status === "unknown" ? {remoteCheck:destination} : {};
  },
  claim() { claims++; return null; },
};
assert.equal((await scope.providerPayload(3)).remoteOffer.id, "prior");
scope.picker = null;
scope.receipt = {status:"unknown"};
assert.equal((await scope.providerPayload(3)).remoteCheck.id, "prior");
const excerpt = {id:"excerpt:" + last, title:"Passage", sourceRecord:{kind:"excerpt"}};
scope.picker = excerpt;
const localOnly = await scope.providerPayload(3);
await scope.apply(3, {action:"save_remote", id:"prior"}, () => true);
assert.equal(localOnly.picker, excerpt.title);
assert.equal(localOnly.remoteOffer, undefined);
assert.equal(localOnly.remoteCheck, undefined);
assert.equal(claims, 0);
assert.equal(scope.picker, excerpt);
assert.equal(scope.task, null);
scope.remote = null;
scope.receipt = null;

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

// Direct app launches leave the review exactly like section navigation.
Object.assign(scope, {section:"apps", workspace:true, sections:["apps"], NAMES:["", "reader", "board"]});
await builtinAccess.revoke("save", actors.shell);
const confirming = () => builtinAccess.projection(actors.shell).links.find(link => link.capability === "save").confirming;
for (const app of ["reader", "board"]) {
  await builtinAccess.review("save", actors.shell);
  assert.equal(confirming(), true);
  assert.equal(await scope.apply(0, {action:app}), app);
  await scope.apply(0, {action:"workspace", section:"apps"});
  assert.equal(confirming(), false);
  assert.equal(builtinAccess.allowed("save"), false);
}

// Only the live Board can confirm an opened image or history copy. Neither
// the file handle nor the receipt's private digest is sent to the app.
{
  const actor = {signal:new AbortController().signal, fitsMailbox:() => true};
  const recipient = {image:{instance:actor}, remove:true};
  const id = crypto.randomUUID();
  const records = new Map(["image-item","history-text"].map(kind => [kind, [id]]));
  let writes = 0;
  const host = {
    crypto, AbortController, AbortSignal, document:{visibilityState:"visible"}, closed:false,
    vms:[,,actor], stopped:() => false, boardRecipient:recipient, section:"home", active:2,
    stateMessage:value => ({value}), openBoardSnapshot:undefined, boardItemError:undefined,
    boardItemRemovalStatus:undefined, library:{boardItems:{
      list:async kind => records.get(kind),
      async remove(pin, live) {
        assert.ok(live());
        assert.equal(pin.sha256, "private");
        writes++;
        records.set(pin.kind, []);
        return "removed";
      },
    }},
  };
  vm.runInNewContext('"use strict";\n' +
    functions("function liveBoardRecipient()", "function imagesVisible(") +
    functions("async function boardItemRemoval(", "function liveFilesBoard("), host);
  for (const kind of records.keys()) {
    const selected = host.openBoardSnapshot = {
      recipient, value:{kind, snapshotId:id}, pin:{kind,id,sha256:"private"}, epoch:crypto.randomUUID(),
    };
    const invoke = (action, payload, allow = true, owner = 2) => host.boardItemRemoval(owner, [{
      phase:"target", event_type:"click", public_id:"board-item-remove" + (action === "review" ? "" : "-" + action),
    }], {action:action + "_board_item_removal",kind,id,...payload}, () => allow);
    const before = writes;
    const epoch = selected.epoch;
    await assert.rejects(invoke("review", {epoch}, true, 3), /directly in Board/);
    await invoke("review", {epoch:"stale"});
    assert.equal(selected.token, undefined);
    await invoke("review", {epoch});
    const frame = await host.boardItemProjection({items:[]});
    assert.equal(frame.boardItemEpoch, epoch);
    assert.equal(JSON.stringify(frame).includes("private"), false);
    const token = frame.boardItemRemoval.token;
    await invoke("cancel", {token});
    await invoke("confirm", {token});
    await invoke("review", {epoch});
    assert.notEqual(selected.token, token);
    await invoke("confirm", {token});
    await invoke("confirm", {token:selected.token}, false);
    assert.equal(writes, before);
    assert.equal((await host.boardItemProjection({})).boardItemRemovalStatus, "gesture");

    const store = host.library.boardItems;
    const {list, remove} = store;
    await invoke("review", {epoch});
    const held = selected.token;
    store.list = async key => {
      if (key === kind) throw Error("read interrupted");
      return list(key);
    };
    const interrupted = await host.boardItemProjection({});
    assert.equal(interrupted.boardListErrors[kind], "failed");
    assert.equal(interrupted.boardSnapshot, selected.value);
    assert.equal(interrupted.boardItemRemovalStatus, undefined);
    assert.equal(interrupted.boardItemRemoval, undefined);
    await invoke("confirm", {token:held});
    await invoke("review", {epoch});
    assert.equal(selected.token, undefined);
    store.list = list;
    await host.boardItemProjection({});
    await invoke("confirm", {token:held});
    assert.equal(writes, before);

    await invoke("review", {epoch});
    store.remove = async () => { throw Error("write interrupted"); };
    await invoke("confirm", {token:selected.token});
    const failed = await host.boardItemProjection({});
    assert.equal(failed.boardItemRemovalStatus, "failed");
    assert.equal(failed.boardSnapshot, selected.value);
    assert.equal(failed.boardItemRemoval, undefined);
    store.remove = remove;
    await invoke("review", {epoch});
    await invoke("confirm", {token:selected.token});
    assert.equal(writes, before + 1);
    assert.equal(host.openBoardSnapshot, undefined);
    assert.equal((await host.boardItemProjection({})).boardItemRemovalStatus, "removed");
    if (kind === "image-item") assert.deepEqual(records.get("history-text"), [id]);
    for (const status of ["missing", "changed", "denied"]) {
      const current = host.openBoardSnapshot = {...selected, epoch:crypto.randomUUID()};
      store.remove = async () => {
        if (status === "denied") throw Object.assign(Error(), {name:"NotAllowedError"});
        return status;
      };
      await invoke("review", {epoch:current.epoch});
      await invoke("confirm", {token:current.token});
      assert.equal(host.openBoardSnapshot, undefined);
      assert.equal((await host.boardItemProjection({})).boardItemRemovalStatus, status);
    }
    store.remove = remove;
    host.openBoardSnapshot = {...selected, epoch:crypto.randomUUID()};
    const missing = await host.boardItemProjection({});
    assert.equal(missing.boardItemReadError, "missing");
    assert.equal(missing.boardSnapshot, undefined);
    assert.equal(writes, before + 1);
    host.boardItemError = undefined;
  }
}

// Rechecking a local copy must not adopt another tab's remote task.
{
  const journal = {webdav:1, sha256:last, bytes:12, result:{status:"unknown"}};
  const restored = [];
  const host = {
    closed:false, task:null, picker:null, receipt:null, status:"", LAST_SAVE:"last-save.json",
    library:{read:async () => journal},
    remote:{restore(record) { restored.push(record); return {status:"unknown"}; }},
  };
  const start = source.indexOf("const localRecovery =");
  const end = source.indexOf("function startSave(", start);
  assert.ok(start >= 0 && end > start);
  vm.runInNewContext(source.slice(start, end) +
    functions("async function checkLocalCopy(", "async function reopenFiles("), host);
  for (const status of ["saved", "recovered"]) {
    host.receipt = {status, file:"Documents/article-" + first.slice(0, 16) + ".txt", sha256:first, bytes:12};
    await host.checkLocalCopy();
    assert.equal(host.receipt.status, "unknown");
    assert.deepEqual(restored, []);
  }
  // Opening the workspace still restores the current durable entry.
  assert.equal((await host.lastSave(host.library, host.remote)).status, "unknown");
  assert.deepEqual(restored, [journal]);
}

// The Shell observes a stable row, without receiving a path or cancellation handle.
{
  const host = {
    section:"activity", active:4, workspace:true, task:null, snapshot:null, importChanged:false,
    receipt:{status:"saved", file:"private.txt", bytes:12}, status:"", stopped:() => false,
    profile:"debug", builtinAccess:null, packageReview:null, boot:{}, vms:[{initial:{}}],
    theme:"dark", prefsError:false, revision:0,
  };
  vm.runInNewContext(functions("let historySequence = 0", "let active = 1, picker") +
    functions("function observe()", "function homePayload(") +
    functions("function changeSection(", "function previewSaveScope("), host);
  const projection = () => structuredClone(host.projection([], "shell", {}));
  const follow = ({id, revision}, change) => host.followActivity(0, [
    {event_type:"click", phase:"target", public_id:"activity-follow-" + id, ...change},
  ], {action:"follow_activity_task", id, revision});
  const admit = () => {
    host.task = {snapshot:{id:"private-stop", revision:1, phase:"waiting", totalBytes:42}};
    host.archiveLastTask();
    host.observe();
  };
  const finish = status => {
    host.task.snapshot = {...host.task.snapshot, phase:"finished", revision:host.task.snapshot.revision + 1};
    host.task.result = {status};
    host.observe();
  };
  const restored = projection().tasks[0];
  assert.deepEqual(Object.keys(restored).sort(), ["bytes", "id", "phase", "revision"]);
  admit();
  const row = projection().tasks[0];
  assert.notEqual(row.id, restored.id);
  assert.deepEqual(projection().tasks[1], restored);
  assert.doesNotMatch(JSON.stringify(projection()), /private/);
  assert.equal(follow(row, {origin_node_id:11}), false);
  assert.equal(follow(row, {public_id:"activity-follow-" + restored.id}), false);
  host.task.snapshot = {...host.task.snapshot, phase:"preparing", revision:2};
  assert.equal(follow(row), false, "the writer advanced since the displayed press");
  host.observe();
  const preparing = projection().tasks[0];
  assert.equal(preparing.id, row.id);
  assert.equal(follow(row), false);
  assert.equal(follow(preparing), true);
  host.changeSection("home");
  finish("conflict");
  assert.equal(projection().activityWatch, null);
  host.changeSection("activity");
  assert.deepEqual(projection().activityWatch, {selected:row.id, updated:true, error:false});
  assert.deepEqual(projection().tasks[0], {id:row.id, phase:"conflict", bytes:undefined, revision:3});
  host.changeSection("home");
  host.changeSection("activity");
  assert.equal(projection().activityWatch.updated, false, "a missed completion is announced for one visit");
  host.receipt = {status:"cancelled"};
  assert.equal(projection().latestSave.status, "cancelled");
  assert.equal(projection().tasks[0].phase, "conflict", "picker cancellation is not a task");
  for (let index = 0; index < 50; index++) {
    admit();
    finish("cancelled");
  }
  assert.equal(projection().tasks.length, 50);
  assert.equal(new Set(projection().tasks.map(item => item.id)).size, 50);
  assert.equal(projection().activityWatch.selected, null);
  assert.equal(follow(preparing), false);
  assert.equal(follow(projection().tasks[0]), true);
  assert.equal(projection().activityWatch.updated, false);
  host.changeSection("home");
  assert.equal(projection().tasks.length, 3);
}

// Choosing, reading and hashing are cancellable. A Home write and its
// verification keep ownership until the actual result arrives.
{
  const bytes = new Uint8Array([1, 2, 3]).buffer;
  const read = Promise.withResolvers(), hash = Promise.withResolvers();
  const written = Promise.withResolvers(), writing = Promise.withResolvers();
  const hashing = Promise.withResolvers();
  let writes = 0, digests = 0;
  const host = {
    crypto, TextEncoder, boardUnavailable:false, closed:false, filesRead:null, filesFrame:null,
    importTask:null, importStatus:"", importChanged:false, recentImport:null,
    filesStorage:null, filesStorageError:null, task:null, picker:null, receipt:null, snapshot:null, remote:null,
    CAPTION_EXTENSIONS:[], importExtensions:["txt"], wake() {},
    localFiles:{chooseLocalFile:() => ({
      result:Promise.resolve({file:{name:"book.txt",size:bytes.byteLength,arrayBuffer:() => read.promise}}),
      cancel() {},
    })},
    digest() { digests++; hashing.resolve(); return hash.promise; },
    library:{
      list:async () => [], stats:async () => ({}), readHome:async () => bytes,
      writeHome() { writes++; writing.resolve(); return written.promise; },
    },
  };
  vm.runInNewContext('"use strict";\n' +
    source.slice(source.indexOf("const IMPORT_LIMIT ="), source.indexOf("const READER_SOURCE =")) +
    functions("async function providerPayload(", "async function saveHome(") +
    functions("function cancel(", "async function applyImages("), host);
  async function start() {
    await host.apply(3, {action:"import_files"}, () => true);
    const {importCancelId, canImportFiles} = await host.providerPayload(3);
    assert.ok(importCancelId);
    assert.equal(canImportFiles, false);
    return {id:importCancelId, result:host.importTask.result};
  }
  const cancel = id => host.apply(3, {action:"cancel_import",id});
  const first = await start();
  await cancel(first.id);
  assert.equal((await host.providerPayload(3)).canImportFiles, true);
  const second = await start();
  await cancel(first.id);
  assert.equal(host.importTask.cancelId, second.id);
  read.resolve(bytes);
  await first.result;
  await hashing.promise;
  assert.equal(digests, 1);
  await cancel(second.id);
  hash.resolve("digest");
  await second.result;
  assert.equal(writes, 0);
  assert.match(host.importStatus, /cancelled/);
  // Existing resolved reads can immediately reach the write boundary.
  const started = host.apply(3, {action:"import_files"}, () => true);
  const selection = host.importTask;
  const id = selection.cancelId;
  assert.ok(id);
  await started;
  await writing.promise;
  await cancel(id);
  const frame = await host.providerPayload(3);
  assert.equal(frame.importCancelId, undefined);
  assert.equal(frame.canImportFiles, false);
  assert.equal(host.importTask, selection);
  written.resolve();
  await selection.result;
  assert.equal(writes, 1);
  assert.equal(host.recentImport, "Imports/book.txt");
}

// Files shares belong to one preview. Blocking prompts is a workspace policy.
{
  const signal = new AbortController().signal;
  const sender = {signal, fitsMailbox: () => true};
  const recipient = {signal};
  const names = ["Documents/article-" + first.slice(0, 16) + ".txt", "Archive/article-" + last.slice(0, 16) + ".txt"];
  const saved = new Map();
  let outcome;
  const host = {
    AbortController, AbortSignal, TextDecoder, TextEncoder, crypto, document:{visibilityState:"visible"},
    task:null, picker:null, importTask:null, snapshot:null, receipt:null, remote:null, importStatus:"",
    closed:false, section:"home", active:3, skin:"columns", stopped:() => false, vms:[,,recipient,sender],
    filesBoard:{sender,recipient,openShared:true}, filesFrame:{epoch:"list", files:names}, filesRequest:0,
    filesRead:async ({candidateId}) => new TextEncoder().encode(candidateId), filesOperation:undefined,
    filesPreview:undefined, filesPreviewPin:undefined, filesPreviewStatus:undefined,
    filesShare:undefined, filesShareReceipt:undefined, filesPolicyStatus:undefined, filesPolicy:undefined,
    stateMessage:value => ({type:"state", value}),
    resources:{filesBoardMessage, prepareBoardShare, readBoardFiles, async confirmFilesBoardShare(_, publish) {
      if (outcome === "deny") throw Object.assign(Error("Cancelled"), {code:"DENIED"});
      return publish(signal);
    }},
    library:{
      read:async key => saved.get(key),
      async withHomeSelection(file, limit, signal, use, capture) { capture({}); return use("version"); },
      async compareAndStoreAuthorized(key, previous, next) {
        if (outcome === "fail") throw Error("Storage full");
        saved.set(key, next);
      },
      async compareAndStore(key, previous, next) { saved.set(key, next); },
    },
  };
  vm.runInNewContext('"use strict";\n' +
    source.slice(source.indexOf("const FILE_PREVIEW_LIMIT"), source.indexOf("async function existing(")) +
    source.slice(source.indexOf("function requireScopeGuard("), source.indexOf("async function write(")) +
    source.slice(source.indexOf("class HomeFileTooLarge "), source.indexOf("class BoardChanged ")) +
    source.slice(source.indexOf("function validHomeVersion("), source.indexOf("function checkHomeVersion(")) +
    source.slice(source.indexOf("async function digest("), source.indexOf("const IMAGE_LIMIT")) +
    functions("const excerptExportPath =", "const unconfirmed =") +
    functions("let filesDownloadActor,", "let boardRecipient,") +
    functions("function liveFilesBoard()", "let epubRead,") +
    functions("async function providerPayload(", "async function saveHome("), host);
  const sharing = async () => (await host.providerPayload(3, "columns", true)).fileSharing;
  async function settle(start) {
    const {promise, resolve} = Promise.withResolvers();
    host.wake = resolve;
    start();
    await promise;
    return sharing();
  }
  const preview = index => settle(() => host.startFilesPreview("list:" + index, () => true));
  for (const [result, message, next] of [
    ["allow", /Shared with Board/, 1], ["deny", /cancelled/, 0], ["fail", /Could not share/, 1],
  ]) {
    outcome = result;
    const original = await preview(0);
    const shared = await settle(() => host.startFilesShare(original.selection, () => true));
    assert.match(shared.status, message);
    if (outcome === "allow") {
      assert.match(shared.status, /Open shared text 1/);
      assert.deepEqual(structuredClone(shared.receipt), {status:"received", ordinal:1});
      assert.equal(shared.shared, saved.get("board-file-snapshots.json").snapshots[0].snapshotId);
      assert.equal(await host.locateSharedText(shared.shared, () => false), undefined);
      assert.equal((await host.locateSharedText(shared.shared, () => true)).text, "list:0");
      host.filesBoard.openShared = false;
      assert.equal((await sharing()).shared, undefined, "earlier Board releases still use numbered entries");
      assert.match((await sharing()).status, /Open shared text 1/);
      assert.equal(await host.locateSharedText(shared.shared, () => true), undefined);
      host.filesBoard.openShared = true;
    } else assert.equal(shared.shared, undefined);
    const renewed = await preview(next);
    assert.equal(await host.locateSharedText(shared.shared, () => true), undefined);
    assert.notEqual(renewed.selection, original.selection);
    assert.equal(renewed.status, undefined, "a new preview must not inherit the previous share result");
  }
  const snapshots = saved.get("board-file-snapshots.json").snapshots;
  assert.deepEqual(Array.from(snapshots, item => item.text), ["list:0"]);
  outcome = "allow";
  const next = await preview(1);
  const shared = await settle(() => host.startFilesShare(next.selection, () => true));
  assert.match(shared.status, /Open shared text 2/);
  const focus = await host.locateSharedText(shared.shared, () => true);
  const rows = saved.get("board-file-snapshots.json").snapshots;
  assert.equal(await host.confirmSharedText(focus, rows), true);
  assert.equal(await host.confirmSharedText(focus, [...rows, rows[1]]), false);
  assert.equal(await host.confirmSharedText(focus, [{...rows[1], text:"changed"}]), false);
  const endpoints = host.filesBoard;
  const checking = host.confirmSharedText(focus, rows);
  host.filesBoard = {...endpoints};
  assert.equal(await checking, false, "a new endpoint pair cannot inherit a pending selection");
  assert.equal((await sharing()).shared, undefined, "a replacement Board cannot reuse a shortcut");
  assert.equal((await sharing()).status, undefined);
  assert.equal((await sharing()).receipt, undefined);
  host.filesBoard = endpoints;
  saved.set("files-board-sharing.json", {version:1, generation:2, blocked:false});
  assert.equal(await host.confirmSharedText(focus, rows), false, "re-enabling sharing cannot restore an old selection");
  assert.equal((await sharing()).status, undefined);
  assert.equal((await sharing()).receipt, undefined);
  saved.set("files-board-sharing.json", {version:1, generation:1, blocked:true});
  assert.equal(await host.confirmSharedText(focus, rows), false);
  assert.equal(await host.locateSharedText(shared.shared, () => true), undefined);
  saved.delete("files-board-sharing.json");
  for (const [count, bytes, reason] of [[32, 1, /32 shared texts/], [5, 52000, /256 KiB/]]) {
    const rows = Array.from({length:count}, () => ({kind:"file-text", snapshotId:crypto.randomUUID(), text:"x".repeat(bytes)}));
    const original = {version:1, snapshots:rows};
    if (count === 5) rows[0].text += "x".repeat((256 << 10) - Buffer.byteLength(JSON.stringify(original)));
    saved.set("board-file-snapshots.json", original);
    const selection = await preview(0);
    const result = await settle(() => host.startFilesShare(selection.selection, () => true));
    assert.match(result.status, reason);
    assert.equal(saved.get("board-file-snapshots.json"), original);
  }
  await host.setFilesSharePolicy(0, () => true);
  assert.equal((await preview(0)).status, "Files sharing with Board blocked.");
  // A blocked or retired sender cannot take back the recipient's own copies.
  host.active = 2;
  host.vms[3] = {...sender};
  host.filesBoard.remove = true;
  host.resources.prepareBoardRemoval = prepareBoardRemoval;
  const key = "board-file-snapshots.json";
  const original = saved.get(key);
  host.boardSnapshotRows = readBoardFiles(original);
  assert.equal(host.liveFilesBoard(), false);
  const id = original.snapshots[0].snapshotId;
  const epoch = host.removalProjection(original).fileSnapshotEpoch;
  assert.ok(epoch);
  await host.handleRemoval({action:"review_shared_text_removal", id, epoch}, () => true);
  const {token} = host.removalProjection(original).fileSnapshotRemoval;
  await host.handleRemoval({action:"confirm_shared_text_removal", id, token}, () => true);
  assert.equal(JSON.stringify(saved.get(key)), JSON.stringify({version:1, snapshots:original.snapshots.slice(1)}));
  host.vms[2] = {...recipient};
  assert.equal(host.removalProjection(saved.get(key)).fileSnapshotEpoch, undefined);

  // Markdown previews use the Files selection grant, never a Board grant.
  host.active = 3;
  host.vms[2] = recipient;
  host.vms[3] = sender;
  saved.delete("files-board-sharing.json");
  const text = "\uFEFF# 标题\r\n*Saved*\r\n";
  const bytes = new TextEncoder().encode(text);
  const sha256 = await host.digest(bytes);
  const path = "Documents/books/excerpt-" + sha256.slice(0, 12) + ".md";
  names.push(path);
  const frame = () => host.providerPayload(3, "columns", true);
  assert.equal((await frame()).fileMarkdownPreview, undefined);
  const version = crypto.randomUUID();
  let pin = {version, sha256, bytes:bytes.length};
  let approved, delivered;
  Object.assign(host, {boot:{}, profile:"release", isSecureContext:true, self:1, top:1,
    HTMLDialogElement: {prototype:{showModal() {}}}, Uint8Array, ArrayBuffer});
  host.resources.confirmFilesDownload = ({current}) => {
    approved = current;
    delivered = current();
    return true;
  };
  host.resources.bindHomeFileRead = gate => request => gate.read({
    ...request, ...gate.current(request.candidateId, request.requestId),
  });
  host.library.withHomeSelection = async (file, limit, signal, use, capture) => {
    assert.equal(file, path);
    assert.equal(limit, 64 << 10);
    const result = await use(version, guard => { assert.ok(guard()); return bytes; });
    capture(pin);
    return result;
  };
  host.bindFilesRead(identities["file-manager"], sender);
  assert.equal((await frame()).fileMarkdownPreview, true);
  assert.equal((await preview(2)).selection, undefined);
  const markdown = await frame();
  assert.equal(markdown.filePreview.text, text);
  assert.ok(markdown.fileDownload);
  assert.equal(host.filesPreviewPin, undefined);
  assert.equal(vm.runInContext("homeReadBuffer(filesPreview.file, filesDownload.bytes)", host), true);
  assert.equal(vm.runInContext("homeReadBuffer(filesFrame.files[0], filesDownload.bytes)", host), false);
  host.startFilesDownload(markdown.fileDownload, () => true);
  assert.equal(approved, undefined, "an unpublished selection cannot download");
  vm.runInContext("filesDownload.published = true", host);
  await settle(() => host.startFilesDownload(markdown.fileDownload, () => true));
  assert.deepEqual(delivered, bytes);
  assert.equal(approved(), undefined, "the grant expires at the end of the download request");
  const suffix = sha256.endsWith("0") ? "1" : "0";
  pin = {...pin, sha256:sha256.slice(0, -1) + suffix};
  await preview(2);
  assert.equal(approved(), undefined, "a new request retires the previous download");
  assert.equal((await frame()).fileDownload, undefined, "the same short filename cannot stand in for a full digest");
  pin = {...pin, sha256, version:crypto.randomUUID()};
  await preview(2);
  assert.equal((await frame()).filePreview, undefined);
  // Build an independent single-pixel export to exercise chunk boundaries.
  const chunk = (kind, body) => {
    const result = Buffer.alloc(body.length + 12);
    result.writeUInt32BE(body.length);
    result.write(kind, 4);
    result.set(body, 8);
    result.writeUInt32BE(crc32(result.subarray(4, -4)), body.length + 8);
    return result;
  };
  const signature = Buffer.from([137,80,78,71,13,10,26,10]);
  const header = (x, y) => {
    const ihdr = Buffer.from([0,0,0,0,0,0,0,0,8,2,0,0,0]);
    ihdr.writeUInt32BE(x);
    ihdr.writeUInt32BE(y, 4);
    return chunk("IHDR", ihdr);
  };
  const data = chunk("IDAT", deflateSync(Buffer.from([0,15,20,30])));
  const end = chunk("IEND", Buffer.alloc(0));
  const png = Buffer.concat([signature, header(1, 1), data, end]);
  for (const tag of ["acTL", "fcTL", "fdAT"]) {
    assert.throws(() => host.checkFilesPng(Buffer.concat([signature, header(1,1),
      chunk(tag, Buffer.alloc(8)), data, end])), /Invalid PNG/);
  }
  const broken = Buffer.from(png);
  broken[41] ^= 1;
  assert.throws(() => host.checkFilesPng(broken), /Invalid PNG/);
  assert.throws(() => host.checkFilesPng(Buffer.concat([png, end])), /Invalid PNG/);
  for (const dim of [[16385, 1], [8192, 4097]]) {
    assert.throws(() => host.checkFilesPng(Buffer.concat([signature, header(...dim), data, end])), /size limit/);
  }
  const image = "Documents/images/image-0123456789abcdef.png";
  names.push(image);
  const content = "data:image/png;base64," + png.toString("base64");
  const imagePin = {version, bytes:png.length, sha256:await host.digest(png)};
  host.library.withHomeSelection = async (file, limit, signal, use, capture, inspect) => {
    assert.equal(file, image);
    assert.equal(limit, 32 << 20);
    const result = await use(version, guard => {
      assert.ok(guard());
      inspect(png);
      return png;
    }, {sizeAfterRead:true});
    capture(imagePin);
    return result;
  };
  host.renderImage = async (input, _, mode) => {
    assert.equal(input, png);
    assert.equal(mode, "preview");
    return "thumbnail";
  };
  host.previewUri = async value => {
    assert.equal(value, "thumbnail");
    return content;
  };
  const opening = preview(3);
  const closeId = host.filesOperation.cancelId;
  assert.ok(closeId);
  await opening;
  const shown = await frame();
  assert.equal(shown.filePreview.closeId, closeId, "pending Cancel and the final preview share one identity");
  assert.equal(shown.filePreview.image, content);
  assert.equal(shown.fileSharing.selection, undefined);
  assert.equal(host.filesPreviewPin, undefined);
  vm.runInContext("filesDownload.published = true", host);
  await settle(() => host.startFilesDownload(shown.fileDownload, () => true));
  assert.equal(delivered, png, "only the approved original may leave the host");
  assert.equal(approved(), undefined);
  await preview(3);
  assert.notEqual((await frame()).filePreview.closeId, closeId);
  host.clearFilesPreview();
  assert.equal((await frame()).fileDownload, undefined);

}
