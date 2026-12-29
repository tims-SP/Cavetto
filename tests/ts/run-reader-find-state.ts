// Spec: docs/product/features/FTR-ECO-003-article-save.md
// One compiled Reader combination. No L7 anchor replay, clipboard singleton,
// desktop, Notes, fake clipboard or Host persistence acceptance.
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
  __cavettoDispatchEvent?: (event: {publicId: string; eventType: string; value?: string; inputEpoch?: number; targetNodeId?: number | undefined}) => void;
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
  feed: {source: "local", revision: 11, titleAnchor: "id-0", canOpen: true, pending: false}};
async function echo() {
  receive!({type: "state", value: structuredClone(payload)});
  await tick!();
}
async function click(publicId: string, expected: unknown = null, targetNodeId?: number) {
  dispatch!({publicId, eventType: "click", targetNodeId});
  await tick!();
  assert.deepEqual(JSON.parse(receive!({type: "drain"})), expected, publicId);
}
let epoch = 0;
async function input(publicId: string, value: string) {
  dispatch!({publicId, eventType: "input", value, inputEpoch: ++epoch});
  await tick!();
  assert.equal(JSON.parse(receive!({type: "drain"})), null);
}
const seenBodies = new Set<number>();
function activeBody(expected: string, page: number, previous?: number) {
  const [id, value] = node("article-body");
  assert.equal(text(id), expected, "exact current body, not a global text match");
  assert.equal(value.attrs.get("selectable"), true);
  assert.equal(text(node("article-title")[0]), sharedTitle);
  assert.equal(text(node("article-page")[0]), `Next page · ${page + 1} / 3`);
  assert.equal(node("article-page")[1].attrs.get("disabled"), page === 2);
  if (previous !== undefined) {
    assert.notEqual(id, previous);
    assert.equal(nodes.has(previous), false, "previous copy owner must be unreachable");
  }
  assert.equal(seenBodies.has(id), false, "a later visit must not resurrect the first selection owner");
  seenBodies.add(id);
  return id;
}
const progress = (id: string, page: number) => ({action: "read_progress", id, page});
const collect = (id: string) => ({action: "collect", id});
await echo();
await click("article-titles");
assert.equal(node("article-viewport")[1].attrs.get("itemCount"), 12);
await input("article-search", sharedTitle);
assert.equal(node("article-matches")[1].attrs.get("value"), "2");
node("article-pick-2");
node("article-pick-9");
await click("article-pick-2", progress(a.id, 0));
const firstOwner = activeBody(a.pages[0] ?? "", 0);
let owner = firstOwner;
await click("article-find");
await input("passage-search", "needle");
assert.equal(node("passage-matches")[1].attrs.get("value"), "2");
await click("passage-next", progress(a.id, 1));
owner = activeBody(a.pages[1] ?? "", 1, owner);
await click("passage-next", progress(b.id, 1));
owner = activeBody(b.pages[1] ?? "", 1, owner);
await click("collect", collect(b.id));
await click("article-page", progress(b.id, 2));
owner = activeBody(b.pages[2] ?? "", 2, owner);
await click("collect", collect(b.id));
await click("passage-prev", progress(b.id, 1));
owner = activeBody(b.pages[1] ?? "", 1, owner);
await click("collect", collect(b.id));
await click("passage-prev", progress(a.id, 1));
owner = activeBody(a.pages[1] ?? "", 1, owner);
await click("collect", collect(a.id));
await click("article-page-prev", progress(a.id, 0));
owner = activeBody(a.pages[0] ?? "", 0, owner);
assert.notEqual(owner, firstOwner);
await click("collect", collect(a.id));
await echo();
assert.equal(node("article-body")[0], owner, "stable Host echo must preserve normal selection");
assert.equal(text(owner), "A opening");
assert.equal(node("article-body")[1].attrs.get("selectable"), true);
await click("collect", collect(a.id));

// A manual page belongs to the selected article in this source, not its index.
await click("article-titles");
await input("article-search", "s");
await click("article-later");
const later = node("article-pick-6")[0];
payload.articles = [...articles.slice(0, 4).reverse(), ...articles.slice(4)];
await echo();
await click("collect", collect(a.id));
assert.equal(node("article-pick-6")[0], later, "a reorder preserves the manual page");
// Shrinking the results clips the last page. A new query starts a new page.
await click("article-later");
node("article-pick-10");
payload.articles = payload.articles.slice(0, 7);
await echo();
const clamped = node("article-pick-6")[0];
await input("article-search", "station");
assert.equal(nodes.has(clamped), false);
node("article-pick-0");
await input("article-search", "s");
await click("article-later");
// Reopening with a different source revision retires both the page and the old click.
const retired = node("article-pick-6")[0];
payload.feed.revision++;
await echo();
assert.equal(text(node("article-selected")[0]), sharedTitle);
assert.equal(nodes.has(retired), false);
await click("article-later");
assert.notEqual(node("article-pick-6")[0], retired);
await click("article-pick-6", null, retired);
await click("article-pick-6", progress("id-6", 0));
console.log("Reader twelve-entry namesake find, cross-page return, current collect and selectable-body ownership passed (compiled App, no OS clipboard claim)");
