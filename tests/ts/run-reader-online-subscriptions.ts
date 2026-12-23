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
function mountReader() {
  nodes.clear();
  rootId = undefined;
  const context: Record<string, unknown> & {
    __cavettoReceive?: (message: {type: string; value?: unknown}) => string;
    __cavettoDispatchEvent?: (event: {publicId: string; eventType: string; targetNodeId?: number; value?: string; inputEpoch?: number}) => void;
    __cavettoTick?: () => void;
  } = {console, setTimeout, clearTimeout, queueMicrotask,
    cavettoEmit(batch: string) { observe(JSON.parse(batch)); }};
  vm.runInNewContext(source, context, {filename: file});
  const {__cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick} = context;
  assert.ok(receive && dispatch && tick);
  return {receive, dispatch, tick};
}
let {receive, dispatch, tick} = mountReader();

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
  receive({type: "state", value: {articles, feed: {...feed, onlineSubscriptions}}});
}
function update(row?: OnlineSubscriptionSource, available = true) {
  project(row && {available, sources: [row]});
  tick();
}
function click(publicId: string, expected: unknown = null, targetNodeId?: number) {
  dispatch({publicId, eventType: "click", ...(targetNodeId === undefined ? {} : {targetNodeId})});
  tick();
  assert.deepEqual(JSON.parse(receive({type: "drain"})), expected, publicId);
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

update({...active, refresh: "cancelled"});
assert.equal(text(prefix + "refresh-state"), "Refresh cancelled");
assert.equal(text(prefix + "saved"), "1 saved articles");
assert.ok(!find(prefix + "cancel"));
assert.equal(text("article-body"), "Local page");

click(prefix + "revoke", action("revoke_subscription"));
update(cached);
click(prefix + "cancel", null, oldCancel);
const renewed: OnlineSubscriptionSource = {...active, requestId: "request-2"};
project({available: true, sources: [renewed]});
click(prefix + "cancel", null, oldCancel);
click(prefix + "cancel", action("cancel_subscription_refresh", {requestId: "request-2"}));
click("reader-open-feed", {action: "open_feed"});

update({...registered, authorization: "authorized", refresh: "succeeded", requestId: "missing-commit"});
assert.ok(!find(prefix + "refresh-state") || text(prefix + "refresh-state") !== "Refresh complete",
  "a success without a committed revision cannot be displayed");

// Existing Reader state is separate from each registered source. The same
// article ID can exist in two independently committed snapshots.
const southPrefix = "reader-online-south-";
const offlineBody = "reader-online-article-body";
const north: OnlineSubscriptionSource = {
  ...authorized, revision: 10, articles: [{id: "same", title: "Shared title", pages: ["North 1", "North 2"]}],
};
const south: OnlineSubscriptionSource = {
  ...north, sourceId: "south", title: "South", url: "https://example.invalid/south",
  articles: [{id: "same", title: "Shared title", pages: ["South 1", "South 2"]}],
};
function sources(rows: readonly OnlineSubscriptionSource[], available = true) {
  project({available, sources: rows});
  tick();
  assert.equal(JSON.parse(receive({type: "drain"})), null, "a Host projection must not start a request");
}
function updated(row: OnlineSubscriptionSource, revision: number, secondPage: string): OnlineSubscriptionSource {
  return {...row, refresh: "succeeded", revision,
    articles: [{id: "same", title: "Shared title", pages: ["North 1", secondPage]}]};
}

sources([]);
sources([north, south], false);
click(prefix + "read-saved");
const northNext = node("reader-online-next-page")[0];
click("reader-online-next-page");
assert.equal(text(offlineBody), "North 2");
click(southPrefix + "read-saved");
click("reader-online-next-page", null, northNext);
assert.equal(text(offlineBody), "South 1", "a retired North page control must not move South");
click(prefix + "read-saved");
assert.equal(text(offlineBody), "North 2");
assert.ok(!find(prefix + "refresh"));
assert.equal(text("article-body"), "Local page");

sources([north, south]);
click(prefix + "refresh", action("refresh_subscription"));
const fetching: OnlineSubscriptionSource = {...north, refresh: "refreshing", requestId: "north-success"};
sources([fetching, south]);
sources([updated(fetching, 10, "Uncommitted replacement"), south]);
assert.equal(text(prefix + "refresh-state"), "Refreshing…", "a completion without a new revision cannot succeed");
assert.equal(text(offlineBody), "North 2");
const committed = updated(fetching, 11, "North updated");
sources([committed, south]);
assert.equal(text(prefix + "refresh-state"), "Refresh complete");
assert.equal(text(offlineBody), "North updated");
click(southPrefix + "read-saved");
assert.equal(text(offlineBody), "South 1");
click(prefix + "read-saved");
assert.equal(text(offlineBody), "North updated");

const failing: OnlineSubscriptionSource = {...committed, refresh: "refreshing", requestId: "north-failure"};
click(prefix + "refresh", action("refresh_subscription"));
sources([failing, south]);
sources([{...updated(failing, 12, "Failed write"), refresh: "failed"}, south]);
assert.equal(text(prefix + "refresh-state"), "Refresh failed");
assert.equal(text(offlineBody), "North updated");

const cancelling: OnlineSubscriptionSource = {...committed, refresh: "refreshing", requestId: "north-cancel"};
click(prefix + "refresh", action("refresh_subscription"));
sources([cancelling, south]);
click(prefix + "cancel", action("cancel_subscription_refresh", {requestId: "north-cancel"}));
sources([updated(cancelling, 90, "Cancelled late result"), south]);
assert.equal(text(offlineBody), "North updated");
sources([{...cancelling, refresh: "cancelled"}, south]);
assert.equal(text(prefix + "refresh-state"), "Refresh cancelled");

const revoking: OnlineSubscriptionSource = {...committed, refresh: "refreshing", requestId: "north-revoke"};
click(prefix + "refresh", action("refresh_subscription"));
sources([revoking, south]);
click(prefix + "revoke", action("revoke_subscription"));
sources([updated(revoking, 99, "Revoked late result"), south]);
assert.equal(text(offlineBody), "North updated");
const revoked: OnlineSubscriptionSource = {...north, authorization: "unauthorized"};
sources([revoked, south]);
assert.ok(!find(prefix + "refresh"));
click(prefix + "review", action("review_subscription"));
sources([{...revoked, authorization: "reviewing", reviewId: "regrant"}, south]);
click(prefix + "confirm", action("confirm_subscription", {reviewId: "regrant"}));
sources([north, south]);
sources([updated(revoking, 99, "Old grant result"), south]);
assert.equal(text(offlineBody), "North updated");

// A subsequent revocation must not forget an earlier cancelled refresh.
sources([cancelling, south]);
sources([updated(cancelling, 90, "Replayed cancelled result"), south]);
assert.equal(text(offlineBody), "North updated", "replaying progress must not revive a cancelled refresh");
assert.equal(text(prefix + "refresh-state"), "No refresh in progress");

click(prefix + "refresh", action("refresh_subscription"));
const currentRequest: OnlineSubscriptionSource = {...committed, refresh: "refreshing", requestId: "north-current"};
sources([currentRequest, south]);
const retiredRevoke = node(prefix + "revoke")[0];
click(prefix + "revoke", action("revoke_subscription"));
// Authorization and refresh are independent fields. A revocation can be
// reported with the last terminal refresh rather than the current request.
sources([{...cancelling, authorization: "unauthorized", refresh: "cancelled"}, south]);
assert.equal(text(prefix + "authorization"), "Not authorized", "old refresh status must not hide revocation");
assert.equal(text(offlineBody), "North updated");
assert.ok(!find(prefix + "refresh") && !find(prefix + "cancel") && !find(prefix + "revoke"));
assert.ok(!find(prefix + "refresh-state"), "a revoked source must not display the stale active refresh");
click(prefix + "revoke", null, retiredRevoke);
click(prefix + "review", action("review_subscription"));
sources([{...revoked, authorization: "reviewing", reviewId: "after-revoke"}, south]);
click(prefix + "confirm", action("confirm_subscription", {reviewId: "after-revoke"}));
sources([north, south]);

click(prefix + "refresh", action("refresh_subscription"));
const resumed: OnlineSubscriptionSource = {...committed, refresh: "refreshing", requestId: "north-resume"};
sources([resumed, south]);
const reopened = updated(resumed, 12, "North resumed");
sources([reopened, south], true);
assert.equal(text(offlineBody), "North resumed");
sources([reopened, south], false);
assert.equal(text(offlineBody), "North resumed");
assert.ok(!find(prefix + "refresh"));
click(southPrefix + "read-saved");
assert.equal(text(offlineBody), "South 1");
assert.equal(text("article-body"), "Local page");

sources([reopened, south]);
click(prefix + "read-saved");
assert.equal(text(offlineBody), "North resumed");
click(prefix + "refresh", action("refresh_subscription"));
const dedupRequest: OnlineSubscriptionSource = {...reopened, refresh: "refreshing", requestId: "north-dedup"};
sources([dedupRequest, south]);
const repeated = {id: "same", title: "Shared title", pages: ["North 1", "North deduplicated"]};
const deduplicated: OnlineSubscriptionSource = {
  ...dedupRequest, refresh: "succeeded", revision: 13,
  articles: [repeated, {id: "next", title: "Another article", pages: ["North next"]},
    {...repeated, pages: [...repeated.pages]}],
};
sources([deduplicated, south]);
assert.equal(text(prefix + "refresh-state"), "Refresh complete", "exact duplicate rows must not reject a commit");
assert.equal(text(prefix + "saved"), "2 saved articles");
assert.equal(text(offlineBody), "North deduplicated");
click("reader-online-next-article");
assert.equal(text(offlineBody), "North next");
assert.equal(disabled("reader-online-next-article"), true);
click("reader-online-previous-article");
click("reader-online-next-page");

click(prefix + "refresh", action("refresh_subscription"));
const collisionRequest: OnlineSubscriptionSource = {...deduplicated, refresh: "refreshing", requestId: "north-collision"};
sources([collisionRequest, south]);
sources([{...collisionRequest, refresh: "succeeded", revision: 14,
  articles: [repeated, {...repeated, pages: ["North 1", "Conflicting article"]}]}, south]);
assert.equal(text(prefix + "refresh-state"), "Refresh failed", "a rejected North result must settle its request");
assert.ok(!find("reader-online-unavailable"), "a rejected result must not disable other sources");
assert.equal(text(prefix + "saved"), "2 saved articles");
assert.equal(text(offlineBody), "North deduplicated", "a conflicting duplicate must preserve the previous article and page");
assert.equal(disabled(southPrefix + "refresh"), false);
click(southPrefix + "read-saved");
assert.equal(text(offlineBody), "South 1");
click(prefix + "read-saved");
assert.equal(text(offlineBody), "North deduplicated");
click(prefix + "refresh", action("refresh_subscription"));
sources([updated(collisionRequest, 14, "Late replacement"), south]);
assert.equal(text(offlineBody), "North deduplicated", "a later result for the rejected request must not publish");

({receive, dispatch, tick} = mountReader());
sources([deduplicated, south], false);
click("reader-source-menu");
assert.ok(!find(prefix + "refresh"));
assert.equal(text(prefix + "saved"), "2 saved articles");
click(prefix + "read-saved");
assert.equal(text(offlineBody), "North 1");
click("reader-online-next-page");
assert.equal(text(offlineBody), "North deduplicated");
const oldNorthBack = node("reader-online-previous-page")[0];
const replacement: OnlineSubscriptionSource = {
  ...registered, title: "Replacement", url: "https://example.invalid/replacement",
  revision: 1, articles: [{id: "same", title: "Shared title", pages: ["Replacement 1", "Replacement 2"]}],
};
sources([replacement, south], false);
assert.ok(!find("reader-online-reading"), "replacing a registered URL must close the old reading session");
click("reader-online-previous-page", null, oldNorthBack);
click(prefix + "read-saved");
assert.equal(text(offlineBody), "Replacement 1", "the replacement must not inherit the old source's page");
click(southPrefix + "read-saved");
assert.equal(text(offlineBody), "South 1");
click(prefix + "read-saved");
sources([south], false);
sources([replacement, south], false);
assert.ok(!find("reader-online-reading"), "a removed source must not reopen automatically when it returns");
sources([deduplicated, south], false);
click(prefix + "read-saved");
assert.equal(text(offlineBody), "North deduplicated", "only the original URL may reuse its in-session place");

console.log("Reader subscription wire, source-scoped snapshot deduplication and offline reading passed (compiled component)");
