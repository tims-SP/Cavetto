// Spec: docs/product/features/FTR-ECO-003-article-save.md
// Exercise Source receipts in the compiled Reader with Linux Host state fixtures.
// Reuse the same-title fixture and scene observer from 31d22973.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

interface ObservedNode { attrs: Map<string, unknown>; children: number[]; text: string }
const nodes = new Map<number, ObservedNode>();
let root: number | undefined;
function observe(ops: unknown[][]) {
  for (const op of ops) {
    const id = op[1];
    if (op[0] === "create" && typeof id === "number") {
      nodes.set(id, {attrs: new Map(), children: [], text: op[2] === "text" ? String(op[4]) : ""});
      if (root === undefined && op[2] === "fragment") root = id;
    } else if (op[0] === "attr" && typeof id === "number" && typeof op[2] === "string") {
      nodes.get(id)?.attrs.set(op[2], op[3]);
    } else if (op[0] === "text" && typeof id === "number" && typeof op[2] === "string") {
      const value = nodes.get(id);
      if (value) value.text = op[2];
    } else if (op[0] === "insert" && typeof id === "number" && typeof op[2] === "number") {
      const child = op[2];
      for (const value of nodes.values()) value.children = value.children.filter(item => item !== child);
      const parent = nodes.get(id);
      assert.ok(parent && nodes.has(child));
      const before = typeof op[3] === "number" ? parent.children.indexOf(op[3]) : -1;
      parent.children.splice(before < 0 ? parent.children.length : before, 0, child);
    } else if (op[0] === "remove" && typeof op[2] === "number") {
      const child = op[2];
      for (const value of nodes.values()) value.children = value.children.filter(item => item !== child);
    }
  }
  // Observe the final atomic batch, preserving detach/reinsert movements.
  if (root !== undefined) {
    const reachable = new Set<number>();
    const visit = (id: number) => {
      if (reachable.has(id)) return;
      const value = nodes.get(id);
      assert.ok(value);
      reachable.add(id);
      value.children.forEach(visit);
    };
    visit(root);
    for (const id of nodes.keys()) if (!reachable.has(id)) nodes.delete(id);
  }
}
function node(publicId: string) {
  const value = Array.from(nodes).find(([, current]) => current.attrs.get("id") === publicId);
  assert.ok(value, publicId);
  return value;
}
function text(id: number): string {
  const value = nodes.get(id);
  assert.ok(value);
  return value.text + value.children.map(text).join("");
}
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
const sharedTitle = "Shared report";
const a = {id: "id-2", title: sharedTitle, pages: ["A opening", "needle A middle", "A ending"]};
const b = {id: "id-9", title: sharedTitle, pages: ["B opening", "needle B middle", "B ending"]};
// Reuse the twelve-entry long-list shape, without scrolling or anchor checks.
const articles = Array.from({length: 12}, (_, index) => index === 2 ? a : index === 9 ? b : {
  id: "id-" + index, title: "Station " + index, pages: ["Background " + index],
});
const payload = {articles, trackProgress: true,
  feed: {source: "local", revision: 11, canOpen: true, pending: false}};
async function echo(value: unknown) {
  receive!({type: "state", value: structuredClone(value)});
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

const openFeed = {action: "open_feed"};
const pendingReceipt = {pending: true, status: "Select one file in the system dialog.", selectionError: null};
const openedStatus = `Opened ${articles.length} articles. A private copy is saved.`;
const welcome = {
  ...payload, articles: [{id: "welcome", title: "Welcome", pages: ["Welcome body"]}],
  feed: {...payload.feed, source: "welcome", revision: 10},
};

await echo(welcome);
const welcomeBody = node("article-body")[0];
assert.equal(text(welcomeBody), "Welcome body");
await click("reader-source-menu");
await click("reader-open-feed", openFeed);
await echo({...welcome, feed: {...welcome.feed, ...pendingReceipt}});
assert.equal(text(node("reader-feed-status")[0]), pendingReceipt.status);
await echo({...payload, feed: {...payload.feed, status: openedStatus, selectionError: null}});
assert.equal(text(node("reader-feed-status")[0]), openedStatus);
assert.equal(nodes.has(welcomeBody), false, "successful import echo retires the prior body");
assert.equal(text(node("article-body")[0]), "Background 0");

await click("article-find");
await input("passage-search", "needle");
assert.equal(node("passage-matches")[1].attrs.get("value"), "2");
await click("passage-next", {action: "read_progress", id: a.id, page: 1});
const aBody = node("article-body")[0];
const aCollect = node("collect")[0];
assert.equal(text(aBody), a.pages[1]);
await click("passage-next", {action: "read_progress", id: b.id, page: 1});
const bBody = node("article-body")[0];
const bCollect = node("collect")[0];
await click("collect", null, aCollect);
assert.notEqual(bBody, aBody);
assert.equal(nodes.has(aBody), false, "the first match cannot keep its body owner");

function assertCurrentBody() {
  const [body, view] = node("article-body");
  assert.equal(body, bBody, "the active selection owner must survive the Source receipt");
  assert.equal(text(body), b.pages[1], "the active body must be B's exact second page");
  assert.equal(view.attrs.get("selectable"), true);
  assert.equal(text(node("article-title")[0]), sharedTitle);
  assert.equal(text(node("article-page")[0]), "Next page · 2 / 3");
}

assertCurrentBody();
await click("reader-source-menu");
assert.equal(text(node("reader-feed-source")[0]), "Local feed");

for (const status of [
  "Selection cancelled. Reading list unchanged.",
  "Choose a valid UTF-8 RSS or Atom feed with 1–64 articles.",
]) {
  await click("reader-open-feed", openFeed);
  await echo({...payload, feed: {...payload.feed, ...pendingReceipt}});
  assert.equal(text(node("reader-feed-status")[0]), pendingReceipt.status);
  const [button, view] = node("reader-open-feed");
  assert.equal(text(button), "Choosing file…");
  assert.equal(view.attrs.get("disabled"), true);
  await click("reader-open-feed");
  assertCurrentBody();

  await echo({...payload, feed: {...payload.feed, status, selectionError: null}});
  assert.equal(text(node("reader-feed-status")[0]), status);
  assert.equal(text(node("reader-feed-source")[0]), "Local feed");
  assert.equal(node("reader-open-feed")[1].attrs.get("disabled"), false);
  assertCurrentBody();
  assert.equal(node("collect")[0], bCollect);
  await click("collect", {action: "collect", id: b.id}, bCollect);
}

// A committed local source can keep the same articles and cursor. The held press belongs to the old revision.
const refreshed = {...payload, feed: {...payload.feed, revision: 12}};
receive({type: "state", value: structuredClone(refreshed)});
await click("collect", null, bCollect);
assert.equal(text(node("article-body")[0]), b.pages[1]);
const refreshedCollect = node("collect")[0];
await click("collect", null, bCollect);
await click("article-page", {action: "read_progress", id: b.id, page: 2});
await click("collect", {action: "collect", id: b.id}, refreshedCollect);
receive({type: "state", value: {...refreshed, collectBlocked: true}});
await click("collect", null, refreshedCollect);
await echo(refreshed);
await click("collect", null, refreshedCollect);
await click("collect", {action: "collect", id: b.id});

// Both namesakes are visible in one filtered list. Preserve the editor on row or source changes.
await echo({...refreshed, openArticle: "id-0"});
await click("article-titles");
await input("article-search", sharedTitle);
const editor = node("article-search")[0];
const slot = "article-pick-2";
const pickA = node(slot)[0];
await echo(refreshed);
assert.equal(node(slot)[0], pickA);
await echo({...refreshed, articles: articles.map(item => item === a ? b : item === b ? a : item)});
await click(slot, null, pickA);
const pickB = node(slot)[0];
receive({type: "state", value: structuredClone(refreshed)});
await click(slot, null, pickB);
const sameId = node(slot)[0];
const nextSource = {...payload, feed: {...payload.feed, revision: 13}};
receive({type: "state", value: structuredClone(nextSource)});
await click(slot, null, sameId);
await click(slot, null, sameId);
assert.equal(node("article-search")[0], editor);
assert.equal(text(node("article-body")[0]), "Background 0");
await click(slot, {action: "read_progress", id: a.id, page: 0}, node(slot)[0]);
await click("collect", {action: "collect", id: a.id});

// The row remains at the same index, but losing the active article retires the whole picker.
const other = node("article-pick-9")[0];
const replacement = {id: "new", title: "New article", pages: ["New opening"]};
receive({type: "state", value: {...nextSource, articles: articles.map(item => item === a ? replacement : item)}});
await click("article-pick-9", null, other);
node("article-missing");

// A stale click must not clear the manually selected second page before validating its row.
await echo({...nextSource, openArticle: "id-0"});
await click("article-titles");
await click("article-later");
const fourth = node("article-pick-4")[0];
const neighbor = node("article-pick-6")[0];
const swapped = [...articles.slice(0, 4), ...articles.slice(4, 6).reverse(), ...articles.slice(6)];
receive({type: "state", value: {...nextSource, articles: swapped}});
await click("article-pick-4", null, fourth);
assert.equal(node("article-pick-6")[0], neighbor);
await click("article-pick-4", {action: "read_progress", id: "id-5", page: 0}, node("article-pick-4")[0]);
assert.equal(node("article-pick-6")[0], neighbor);
assert.equal(text(node("article-body")[0]), "Background 5");

console.log("READER_READ_SAVE_SOURCE_OK: same-title second match survives cancelled and invalid Source receipts");
