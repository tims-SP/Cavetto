// Spec: docs/product/features/FTR-ECO-003-article-save.md
// Actual compiled Reader controls and drain requests; Host results below are
// isolated state fixtures, not OPFS, native persistence or WASM acceptance.
import assert from "node:assert/strict";
import vm from "node:vm";
import { readFileSync } from "node:fs";
import { debugBundle } from "./foundation-bundle.js";
import type { SubscriptionDirectory, SubscriptionPreview } from "../../apps/foundation/reader-subscriptions.js";

interface ObservedNode { attrs: Map<string, unknown>; children: number[]; text: string }
const nodes = new Map<number, ObservedNode>();
let rootId: number | undefined;
function observe(ops: unknown[][]) {
  for (const op of ops) {
    const id = op[1];
    if (op[0] === "create" && typeof id === "number") {
      nodes.set(id, {attrs: new Map(), children: [], text: op[2] === "text" ? String(op[4]) : ""});
      if (rootId === undefined && op[2] === "fragment") rootId = id;
    } else if (op[0] === "attr" && typeof id === "number" && typeof op[2] === "string") {
      nodes.get(id)?.attrs.set(op[2], op[3]);
    } else if (op[0] === "text" && typeof id === "number" && typeof op[2] === "string") {
      const node = nodes.get(id);
      if (node) node.text = op[2];
    } else if (op[0] === "insert" && typeof id === "number" && typeof op[2] === "number") {
      const child = op[2];
      for (const node of nodes.values()) node.children = node.children.filter(value => value !== child);
      const parent = nodes.get(id);
      assert.ok(parent && nodes.has(child), "insert must reference created nodes");
      const before = typeof op[3] === "number" ? parent.children.indexOf(op[3]) : -1;
      parent.children.splice(before < 0 ? parent.children.length : before, 0, child);
    } else if (op[0] === "remove" && typeof op[2] === "number") {
      const child = op[2];
      for (const node of nodes.values()) node.children = node.children.filter(value => value !== child);
    }
  }
  // Match Scene's atomic batch boundary: detached nodes may be inserted again
  // in this batch. Only prune nodes outside the final root after all ops.
  if (rootId !== undefined) {
    const reachable = new Set<number>();
    const visit = (id: number) => {
      if (reachable.has(id)) return;
      const value = nodes.get(id);
      assert.ok(value, "reachable node must exist");
      reachable.add(id);
      value.children.forEach(visit);
    };
    visit(rootId);
    for (const id of nodes.keys()) if (!reachable.has(id)) nodes.delete(id);
  }
}
function find(publicId: string) {
  return Array.from(nodes).find(([, node]) => node.attrs.get("id") === publicId);
}
function node(publicId: string) {
  const found = find(publicId);
  assert.ok(found, publicId);
  return found;
}
function content(id: number): string {
  const value = nodes.get(id);
  return value ? value.text + value.children.map(content).join("") : "";
}
const text = (id: string) => content(node(id)[0]);
const disabled = (id: string) => node(id)[1].attrs.get("disabled") === true;
const {file, source} = debugBundle("feed-reader");
const context: Record<string, unknown> & {
  __cavettoReceive?: (message: {type: string; value?: unknown}) => string;
  __cavettoDispatchEvent?: (event: {publicId: string; eventType: string; targetNodeId?: number; value?: string; inputEpoch?: number}) => void;
  __cavettoTick?: () => void;
} = {console, setTimeout, clearTimeout, queueMicrotask,
  cavettoEmit(batch: string) { observe(JSON.parse(batch)); }};
vm.runInNewContext(source, context, {filename: file});
const {__cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick} = context;
assert.ok(receive && dispatch && tick);
interface Opml {
  available: boolean;
  catalog: SubscriptionDirectory;
  removalToken?: string;
  preview?: SubscriptionPreview | null;
  unavailable?: boolean;
  status?: string;
}
function queue(opml: Opml, pending = false, saveBusy = false) {
  receive!({type: "state", value: structuredClone({
    articles: [{id: "reading", title: "Current article", pages: ["Current page"]}],
    feed: {source: "local", revision: 7, canOpen: true, pending, saveBusy, opml},
  })});
}
async function load(opml: Opml, pending = false) {
  queue(opml, pending);
  await tick!();
}
async function click(publicId: string, expected: unknown = null, targetNodeId?: number) {
  dispatch!({publicId, eventType: "click", ...(targetNodeId === undefined ? {} : {targetNodeId})});
  await tick!();
  assert.deepEqual(JSON.parse(receive!({type: "drain"})), expected, publicId);
}
let epoch = 0;
async function input(publicId: string, value: string) {
  dispatch!({publicId, eventType: "input", value, inputEpoch: ++epoch});
  await tick!();
  assert.equal(JSON.parse(receive!({type: "drain"})), null);
}
const a = {url: "https://alpha.example/feed.xml", title: "Alpha", folder: "Original"};
const b = {url: "https://beta.example/feed.xml", title: "Beta", folder: "Imported"};
const c = {url: "https://gamma.example/feed.xml", title: "Gamma", folder: "Retry"};
const original: SubscriptionDirectory = {version: 1, entries: [a]};
const pair: SubscriptionDirectory = {version: 1, entries: [a, b]};
const triple: SubscriptionDirectory = {version: 1, entries: [a, b, c]};
await load({available: true, catalog: original});
await click("reader-source-menu");
await click("reader-open-opml", {action: "open_opml"});
await load({available: true, catalog: original, preview: {token: "replaced-preview", entries: [c], skipped: 0}});
const replaced = node("reader-confirm-opml")[0];
await click("reader-open-opml", {action: "open_opml"});
await load({available: true, catalog: original, preview: {token: "duplicate-preview", entries: [a, b, b], skipped: 2}});
assert.equal(text("reader-opml-preview"), "1 new · 4 skipped");
await click("reader-confirm-opml", null, replaced);
await click("reader-confirm-opml", {action: "confirm_opml", token: "duplicate-preview", catalog: pair});
await load({available: true, catalog: pair, preview: null, status: "Subscriptions imported."});
await click("reader-source-menu");
await click("reader-source-menu");
assert.equal(text("reader-subscription-count"), "Saved directory · 2 subscriptions");
assert.equal(find("reader-confirm-opml"), undefined);
await input("reader-opml-name", "Repeated.opml");
await click("reader-export-opml", {action: "export_opml", name: "Repeated.opml"});

// Re-previewing saved sources cannot enable another import or grow the proposal.
await click("reader-open-opml", {action: "open_opml"});
await load({available: true, catalog: pair, preview: {token: "repeat-only", entries: [a, b, b], skipped: 0}});
assert.equal(text("reader-opml-preview"), "0 new · 3 skipped");
assert.equal(disabled("reader-confirm-opml"), true);
await click("reader-confirm-opml");

// A failed confirmation retains the last known catalog. Preview remains a
// recovery entry, while confirmation/export wait for the Host's fresh read.
await load({available: true, catalog: pair, preview: {token: "failed-attempt", entries: [b, c, c], skipped: 0}});
const retired = node("reader-confirm-opml")[0];
await click("reader-confirm-opml", {action: "confirm_opml", token: "failed-attempt", catalog: triple});
const failed = {available: true, catalog: pair,
  preview: {token: "failed-attempt", entries: [b, c, c], skipped: 0}, unavailable: true,
  status: "Could not confirm the save. Preview again to recheck saved subscriptions before retrying."};
await load(failed);
assert.equal(text("reader-subscription-count"), "Directory unavailable · last known 2 subscriptions");
assert.equal(disabled("reader-export-opml"), true);
assert.equal(disabled("reader-confirm-opml"), true, "the failed proposal must stay visible but cannot confirm");
assert.equal(disabled("reader-open-opml"), false);
await click("reader-confirm-opml");
await click("reader-export-opml");
await click("reader-confirm-opml", null, retired);
await click("reader-source-menu");
await click("reader-source-menu");
assert.equal(text("reader-subscription-count"), "Directory unavailable · last known 2 subscriptions");
assert.equal(disabled("reader-confirm-opml"), true);
// Native read/write failure uses the same retained-preview shape.
await load({...failed, status: "Could not save this feed. Check your profile and available space."});
assert.equal(disabled("reader-confirm-opml"), true);
await click("reader-confirm-opml");
await click("reader-open-opml", {action: "open_opml"});
await load({available: true, catalog: pair, preview: {token: "fresh-retry", entries: [a, b, c, c], skipped: 0}});
assert.equal(text("reader-opml-preview"), "1 new · 3 skipped");
await click("reader-confirm-opml", null, retired);
await click("reader-confirm-opml", {action: "confirm_opml", token: "fresh-retry", catalog: triple});
await load({available: true, catalog: pair, preview: {token: "fresh-retry", entries: [a, b, c, c], skipped: 0}}, true);
assert.equal(disabled("reader-confirm-opml"), true);
await click("reader-confirm-opml");
await load({available: true, catalog: triple, preview: null});
await click("reader-source-menu");
await click("reader-source-menu");
assert.equal(text("reader-subscription-count"), "Saved directory · 3 subscriptions");
await click("reader-export-opml", {action: "export_opml", name: "Subscriptions.opml"});
// A Native CAS conflict clears its proposal instead; it must still expose
// the last known directory without permitting export from unavailable data.
await load({available: true, catalog: triple, preview: null, unavailable: true,
  status: "Subscriptions changed. Reopen Cavetto before importing."});
assert.equal(text("reader-subscription-count"), "Directory unavailable · last known 3 subscriptions");
assert.equal(find("reader-confirm-opml"), undefined);
assert.equal(disabled("reader-export-opml"), true);
await click("reader-export-opml");
// A save or a new directory preview can reach the app before the held press.
const ready = {available: true, catalog: original, preview: {token: "first", entries: [b], skipped: 0}};
for (const id of ["reader-open-opml", "reader-export-opml", "reader-cancel-opml", "reader-confirm-opml"]) {
  await load(ready);
  const [held] = node(id);
  assert.equal(disabled(id), false);
  queue(ready, false, true);
  await click(id, null, held);
  assert.equal(disabled(id), true);
}
for (const id of ["reader-cancel-opml", "reader-confirm-opml"]) {
  await load(ready);
  const [held] = node(id);
  await load({...ready, status: "Review the preview"});
  assert.equal(node(id)[0], held, "the same proposal must keep its controls");
  queue({...ready, preview: {...ready.preview, token: "replacement"}});
  await click(id, null, held);
  assert.notEqual(node(id)[0], held);
  await click(id, id === "reader-cancel-opml" ? {action: "cancel_opml"}
    : {action: "confirm_opml", token: "replacement", catalog: pair});
}

// A full directory can be repaired without replacing it. The first press
// and Cancel are local, and a held confirmation cannot follow a new offer.
const full: SubscriptionDirectory = {version: 1, entries: Array.from({length: 32}, (_, i) =>
  ({url: "https://feed" + i + ".example/feed.xml", title: "Feed " + i, folder: ""}))};
const room: SubscriptionDirectory = {version: 1, entries: full.entries.slice(1)};
const offered = {available: true, catalog: full, removalToken: "directory-1"};
await load({available: true, catalog: full});
await click("reader-directory");
await click("reader-directory-pick-0");
assert.equal(find("reader-directory-remove"), undefined);
await load(offered);
assert.match(text("reader-directory-full"), /Directory full/);
await click("reader-directory-remove");
await click("reader-directory-remove-cancel");
assert.equal(find("reader-directory-remove-confirm-0"), undefined);
await click("reader-directory-remove");
const confirm = node("reader-directory-remove-confirm-0")[0];
await load({...offered, status: "Directory available"});
assert.equal(node("reader-directory-remove-confirm-0")[0], confirm);
queue({...offered, removalToken: "directory-2"});
await click("reader-directory-remove-confirm-0", null, confirm);
assert.equal(find("reader-directory-remove-confirm-0"), undefined);
await click("reader-directory-remove");
await click("reader-directory-remove-confirm-0", {action: "remove_opml", token: "directory-2", index: 0});
await load({available: true, catalog: room, removalToken: "directory-3"});
assert.equal(find("reader-directory-full"), undefined);
assert.equal(find("reader-directory-remove"), undefined);
await load({available: true, catalog: room, preview: {token: "after-removal", entries: [a], skipped: 0}});
assert.equal(text("reader-opml-preview"), "1 new · 0 skipped");
await click("reader-confirm-opml", {action: "confirm_opml", token: "after-removal",
  catalog: {version: 1, entries: [...room.entries, a]}});

// Exercise the Web confirmation boundary with the same saved and preview
// entries. The real L2 parser and storage are covered by the packaged host.
{
  const host = readFileSync("platforms/web/cavetto-foundation.js", "utf8");
  function block(start: string, end: string) {
    const from = host.indexOf(start);
    const to = host.indexOf(end, from);
    assert(from >= 0 && to > from, start);
    return host.slice(from, to);
  }
  function section(start: string, end: string) {
    return block("  async function " + start + "(", "  async function " + end + "(");
  }
  const source = section("validateOpml", "restoreOpml") + section("applyOpml", "poll") + "\napplyOpml";
  // The chooser has already returned. A stalled local read must release
  // Reader, and its late bytes cannot replace a successful second preview.
  {
    let release!: (data: ArrayBuffer) => void;
    const delayed = new Promise<ArrayBuffer>(resolve => { release = resolve; });
    let deadline = new AbortController();
    let parses = 0, wakes = 0;
    let choice: unknown = {file: {name: "slow.opml", size: 1, arrayBuffer: () => delayed}};
    const view = {
      TextDecoder, crypto, AbortSignal: {timeout: () => deadline.signal},
      closed: false, canOpenOpml: true, opmlUnavailable: false, opmlBusy: false,
      opmlCatalog: original, readerSite: undefined, feedTask: null, opmlTask: null, opmlStatus: "",
      opmlPreview: null as SubscriptionPreview | null,
      localFiles: {chooseLocalFile: () => ({result: Promise.resolve(choice)}), readLocalFeed: () => delayed},
      resources: {previewOpml() { parses++; return {entries: [b], skipped: 0}; }},
      wake() { wakes++; }, restoreOpml() {}, updateReader() {}, publish() {},
      filesPreviewChanged: false, boardSharingChanged: false, epubImport: null, bookScan: null,
    };
    // poll also drains timer wakes. Use the host's actual scheduler and
    // initial VM set, which has no mounted providers in this chooser scope.
    const scheduler = block("const APPS = [", "const NAMESPACE =") +
      block("  const vms = [];", "  let task =") +
      block("  let frameProof, published =", "  let recent =") +
      block("  function collectBatches(", "  function collect(");
    const picker = vm.runInNewContext(scheduler + section("readSelection", "applyOpml") +
      section("poll", "loadShellBundle") + "\nenableTimers(true);\n({selectOpml, poll, readSelection})", view);
    const turn = () => new Promise<void>(resolve => setImmediate(resolve));
    const feed = picker.readSelection(view.localFiles.chooseLocalFile());
    await picker.selectOpml();
    await turn();
    deadline.abort();
    await turn();
    assert.equal((await Promise.race([feed, turn()]))?.code, "READER_TIMEOUT");
    assert.equal(wakes, 1, "finished selection must wake Reader after an OPML read timeout");
    await picker.poll();
    assert.equal(view.opmlTask, null);
    assert.match(view.opmlStatus, /timed out/i);
    deadline = new AbortController();
    choice = {file: new File(["b"], "retry.opml")};
    await picker.selectOpml();
    await turn();
    await picker.poll();
    assert.deepEqual(view.opmlPreview?.entries, [b]);
    release(new ArrayBuffer(1));
    await turn();
    assert.equal(parses, 1);
    assert.equal(wakes, 2);
    for (const [result, status] of [
      [{code: "CANCELLED"}, /cancelled/i], [{code: "DENIED"}, /directly/i],
      [{code: "BUSY"}, /other file/i], [{code: "TIMEOUT"}, /timed out/i],
      [{file: {name: "short.opml", size: 2, arrayBuffer: () => delayed}}, /could not read/i],
    ] as const) {
      choice = result;
      await picker.selectOpml();
      await turn();
      await picker.poll();
      assert.equal(view.opmlPreview, null);
      assert.match(view.opmlStatus, status);
    }
  }
  for (const [entries, token, expected] of [
    [[b, a], "current", true], [[a, c], "current", true], [[a, b], "retired", false],
    [[], "current", false], [[b], "current", false], [[a, {...b, title: "Changed"}], "current", false],
    [[a, {...b, folder: "Other"}], "current", false], [[a, {...b, url: a.url + "/other"}], "current", false],
    [[{...a, title: "Changed"}, b], "current", false],
  ] as const) {
    const writes: SubscriptionDirectory[] = [];
    const apply = vm.runInNewContext(source, {
      canOpenOpml: true, task: null, readerSite: undefined, feedTask: null, opmlTask: null, opmlBusy: false, opmlUnavailable: false,
      opmlPreview: {token: "current", entries: [b, c]}, opmlSaved: original, opmlCatalog: original,
      OPML_KEY: "reader-subscriptions.json", OPML_LIMIT: 262144,
      library: {compareAndStore(_key: string, previous: unknown, next: SubscriptionDirectory) {
        assert.equal(previous, original);
        writes.push(next);
      }},
      updateReader() {}, resources: {exportOpml() {}}, AbortSignal,
    });
    const catalog = {version: 1, entries};
    await apply({action: "confirm_opml", token, catalog});
    assert.deepEqual(writes, expected ? [catalog] : []);
  }
  // Exercise the same removal binding that the Host adds to the Reader
  // projection. A stale directory or retired actor cannot win the write.
  const binding = host.indexOf("  let opmlRemoval;");
  const end = host.indexOf("  function readerValue(", binding);
  assert(binding >= 0 && end > binding);
  for (const mode of ["remove", "last", "conflict", "retire"]) {
    const catalog = mode === "last" ? original : full;
    const actor = new AbortController();
    let stored = mode === "conflict" ? pair : catalog;
    let writes = 0;
    const view = {
      canOpenOpml: true, closed: false, task: null, feedTask: null, readerSite: undefined,
      opmlTask: null, opmlBusy: false, opmlPreview: null, opmlUnavailable: false, opmlStatus: "",
      opmlSaved: catalog, opmlCatalog: catalog, vms: [null, {signal: actor.signal, fitsMailbox: () => true}],
      OPML_KEY: "reader-subscriptions.json", OPML_LIMIT: 262144, AbortSignal, crypto,
      updateReader() {}, resources: {exportOpml() {}},
      library: {compareAndStore(_key: string, expected: SubscriptionDirectory,
        next: SubscriptionDirectory, _limit: number, current: () => boolean) {
        if (mode === "retire") actor.abort();
        if (!current() || JSON.stringify(expected) !== JSON.stringify(stored)) throw Error("Directory changed");
        writes++;
        stored = structuredClone(next);
      }},
    };
    const api = vm.runInNewContext(host.slice(binding, end) + source + "\n;({offerOpmlRemoval, applyOpml})", view);
    const token = api.offerOpmlRemoval();
    assert.ok(token);
    assert.equal(api.offerOpmlRemoval(), token);
    await api.applyOpml({action: "remove_opml", token: "retired", index: 0});
    await api.applyOpml({action: "remove_opml", token, index: catalog.entries.length});
    assert.equal(writes, 0);
    await api.applyOpml({action: "remove_opml", token, index: 0});
    const saved = mode === "remove" || mode === "last";
    assert.equal(writes, saved ? 1 : 0);
    assert.equal(view.opmlUnavailable, !saved);
    assert.deepEqual(stored, saved ? {version: 1, entries: catalog.entries.slice(1)}
      : mode === "conflict" ? pair : full);
    assert.notEqual(api.offerOpmlRemoval(), token);
    await api.applyOpml({action: "remove_opml", token, index: 0});
    assert.equal(writes, saved ? 1 : 0);
  }
  // A missing or changed directory needs a fresh preview. A conflict at
  // the destination alone still permits retry under a different filename.
  for (const stored of [original, pair, undefined, null]) {
    let attempts = 0;
    const view = {
      canOpenOpml: true, task: null, readerSite: undefined, feedTask: null, opmlTask: null, opmlBusy: false,
      opmlUnavailable: false, opmlSaved: original, opmlCatalog: original, opmlStatus: "",
      closed: false, opmlPreview: null, crypto,
      vms: [null, {signal: new AbortController().signal, fitsMailbox: () => true}],
      OPML_KEY: "reader-subscriptions.json", OPML_LIMIT: 262144, AbortSignal, TextEncoder,
      library: {
        read() { if (stored === null) throw Error("unreadable"); return structuredClone(stored); },
        writeHome() { attempts++; throw Error("conflict"); },
      },
      updateReader() {}, resources: {exportOpml() { return {text: "OPML", count: 1}; }},
    };
    const api = vm.runInNewContext(host.slice(binding, end) + source + "\n;({offerOpmlRemoval, applyOpml})", view);
    const before = api.offerOpmlRemoval();
    assert.ok(before);
    await api.applyOpml({action: "export_opml", name: "Subscriptions.opml"});
    const after = api.offerOpmlRemoval();
    assert.notEqual(after, before);
    assert.equal(Boolean(after), stored === original);
    assert.equal(attempts, stored === original ? 1 : 0);
    assert.equal(view.opmlUnavailable, stored !== original);
    assert.match(view.opmlStatus, stored === original ? /filename/i : /preview/i);
  }
}
console.log("Reader OPML duplicate, failed-confirmation recovery, bounded retry, stale target and reopen/export wiring passed (compiled App/state fixtures only)");
