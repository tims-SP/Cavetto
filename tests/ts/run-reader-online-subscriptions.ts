// Spec: docs/product/features/FTR-ECO-003-article-save.md
// Actual compiled Reader controls and drain requests; Host results below are
// isolated state fixtures, not OPFS, native persistence or WASM acceptance.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";
import type { OnlineSubscriptionSource, OnlineSubscriptions } from "../../apps/foundation/reader-online-subscriptions.js";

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

const feed = {source: "local", revision: 4, canOpen: true, pending: false};
const articles = [{id: "local", title: "Local article", pages: ["Local page"]}];
const offline = [{id: "saved", title: "Cached article", pages: ["Cached page"]}];
const registered: OnlineSubscriptionSource = {
  sourceId: "north", title: "North", url: "https://example.invalid/north",
  authorization: "unauthorized", reviewId: null, refresh: "idle", requestId: null,
  revision: null, articles: [],
};
const cached: OnlineSubscriptionSource = {...registered, revision: 1, articles: offline};
const authorized: OnlineSubscriptionSource = {...cached, authorization: "authorized"};
const prefix = "reader-online-north-";

function project(onlineSubscriptions?: OnlineSubscriptions) {
  receive!({type: "state", value: {articles, feed: {...feed, onlineSubscriptions}}});
}
function update(row?: OnlineSubscriptionSource, available = true) {
  project(row && {available, sources: [row]});
  tick!();
}
function click(publicId: string, expected: unknown = null, targetNodeId?: number) {
  dispatch!({publicId, eventType: "click", ...(targetNodeId === undefined ? {} : {targetNodeId})});
  tick!();
  assert.deepEqual(JSON.parse(receive!({type: "drain"})), expected, publicId);
}
const action = (name: string, extra?: Record<string, unknown>) =>
  ({action: name, sourceId: "north", ...extra});

update();
click("reader-source-menu");
assert.match(text("reader-online-unavailable"), /unavailable/);
assert.ok(!find(prefix + "refresh"));
assert.equal(text("article-body"), "Local page");

update(cached, false);
assert.match(text("reader-online-unavailable"), /unavailable/);
assert.equal(text(prefix + "saved"), "1 saved articles");
assert.ok(!find(prefix + "review"));

update(registered);
assert.equal(text(prefix + "authorization"), "Not authorized");
assert.equal(text(prefix + "refresh-state"), "No refresh in progress");
click(prefix + "review", action("review_subscription"));
update({...registered, authorization: "reviewing", reviewId: "review-old"});
assert.equal(text(prefix + "authorization"), "Review authorization");
const oldReview = node(prefix + "confirm")[0];
project({available: true, sources: [{...registered, authorization: "reviewing", reviewId: "review-live"}]});
click(prefix + "confirm", null, oldReview);
click(prefix + "confirm", action("confirm_subscription", {reviewId: "review-live"}));

update(authorized);
assert.equal(text(prefix + "authorization"), "Authorized");
click(prefix + "refresh", action("refresh_subscription"));
const active: OnlineSubscriptionSource = {...authorized, refresh: "refreshing", requestId: "request-1"};
update(active);
assert.equal(text(prefix + "refresh-state"), "Refreshing…");
assert.equal(disabled(prefix + "refresh"), true);
const oldCancel = node(prefix + "cancel")[0];
click(prefix + "cancel", action("cancel_subscription_refresh", {requestId: "request-1"}));

for (const [refresh, label] of [
  ["cancelled", "Refresh cancelled"], ["failed", "Refresh failed"], ["succeeded", "Refresh complete"],
] as const) {
  update({...active, refresh});
  assert.equal(text(prefix + "refresh-state"), label);
  assert.equal(text(prefix + "saved"), "1 saved articles");
  assert.ok(!find(prefix + "cancel"));
  assert.equal(text("article-body"), "Local page");
}

click(prefix + "revoke", action("revoke_subscription"));
update(cached);
click(prefix + "cancel", null, oldCancel);
const renewed: OnlineSubscriptionSource = {...active, requestId: "request-2"};
project({available: true, sources: [renewed]});
click(prefix + "cancel", null, oldCancel);
click(prefix + "cancel", action("cancel_subscription_refresh", {requestId: "request-2"}));
click("reader-open-feed", {action: "open_feed"});

update({...registered, authorization: "authorized", refresh: "succeeded", requestId: "missing-commit"});
assert.ok(!find(prefix + "refresh-state"), "a success without a committed revision cannot be displayed");
console.log("Reader online subscription wire, states and guarded controls passed (compiled component)");
