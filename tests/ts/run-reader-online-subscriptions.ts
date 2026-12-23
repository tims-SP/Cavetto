// Spec: docs/product/features/FTR-ECO-003-article-save.md
// Actual compiled Reader controls and drain requests; Host results below are
// isolated state fixtures, not OPFS, native persistence or WASM acceptance.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";
import type { OnlineSubscriptionSource, OnlineSubscriptions } from "../../apps/foundation/reader-online-subscriptions.js";
import { readResourceReview, readerResourceReviewDeclaration } from "../../apps/foundation/reader-resource-review.js";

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
function mountReader(capabilityCall?: (domain: string, method: string, payload: string) => unknown) {
  nodes.clear();
  rootId = undefined;
  const context: Record<string, unknown> & {
    __cavettoReceive?: (message: {type: string; value?: unknown}) => string;
    __cavettoDispatchEvent?: (event: {publicId: string; eventType: string; targetNodeId?: number; value?: string; inputEpoch?: number}) => void;
    __cavettoTick?: () => void;
  } = {console, setTimeout, clearTimeout, queueMicrotask, __cavettoCapabilityCall: capabilityCall,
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

function project(onlineSubscriptions?: OnlineSubscriptions & {reviewResult?: unknown; reviewResultOwner?: "reader"}, resourceReview?: unknown) {
  receive({type: "state", value: {articles, feed: {...feed, onlineSubscriptions, resourceReview}}});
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

function checkResourceReviewResults() {
  const a = {...cached, revision: 4, articles: [{id: "same", title: "A", pages: ["A first", "A saved"]}]};
  const b = {
    ...cached, sourceId: "south", title: "B", url: "https://example.invalid/south", revision: 7,
    articles: [{id: "same", title: "B", pages: ["B saved"]}],
  };
  type ReviewSource = {sourceId: string; url: string} & (
    {phase: "idle" | "reviewing"} | {phase: "refreshing"; requestId: string}
  );
  const reviewA = {sourceId: a.sourceId, url: a.url};
  const reviewB = {sourceId: b.sourceId, url: b.url};
  const show = (left: OnlineSubscriptionSource, right: OnlineSubscriptionSource, ...sources: ReviewSource[]) => {
    project({available: false, sources: [left, right]}, {version: 1, sources});
    tick();
    assert.equal(JSON.parse(receive({type: "drain"})), null, "a response frame must not emit an action");
  };
  const idleA = {...reviewA, phase: "idle" as const};
  const idleB = {...reviewB, phase: "idle" as const};
  show(a, b, idleA, idleB);
  click("reader-source-menu");
  click(prefix + "read-saved");
  click("reader-online-next-page");
  assert.equal(text("reader-online-article-body"), "A saved");

  const oldReview = node(prefix + "review")[0];
  click(prefix + "review", action("review_subscription"));
  show(a, b, {...reviewA, phase: "reviewing"}, idleB);
  click(prefix + "confirm");
  const pendingA = {...a, refresh: "refreshing" as const, requestId: "request-a"};
  const pendingB = {...b, refresh: "refreshing" as const, requestId: "request-b"};
  const refreshingA = {...reviewA, phase: "refreshing" as const, requestId: "request-a"};
  const refreshingB = {...reviewB, phase: "refreshing" as const, requestId: "request-b"};
  show(pendingA, pendingB, refreshingA, refreshingB);

  const committedA = {
    ...pendingA, refresh: "succeeded" as const, revision: 5,
    articles: [{id: "same", title: "A", pages: ["A first", "A committed"]}],
  };
  show({...committedA, requestId: "request-b"}, pendingB, idleA, refreshingB);
  assert.equal(text("reader-online-article-body"), "A saved", "B's request must not replace A's article");
  assert.ok(!find(prefix + "review"), "an unmatched result must not reopen review while A's request is active");
  click(prefix + "review", null, oldReview);
  show({...committedA, url: b.url}, pendingB, idleA, refreshingB);
  assert.equal(text("reader-online-article-body"), "A saved", "B's resource must not replace A's article");
  show(committedA, pendingB, idleA, refreshingB);
  assert.equal(text("reader-online-article-body"), "A committed", "A must settle using its original request when review returns to idle");
  assert.equal(text(prefix + "refresh-state"), "Refresh complete");

  click("reader-online-south-read-saved");
  assert.equal(text("reader-online-article-body"), "B saved");
  show(committedA, {...pendingB, refresh: "failed"}, idleA, idleB);
  assert.equal(text("reader-online-south-refresh-state"), "Refresh failed");
  assert.equal(text("reader-online-article-body"), "B saved");

  click(prefix + "read-saved");
  click(prefix + "review", action("review_subscription"));
  const retry = {...pendingA, requestId: "request-a-retry"};
  show(retry, b, {...refreshingA, requestId: retry.requestId}, idleB);
  click(prefix + "cancel", action("cancel_subscription_refresh", {requestId: retry.requestId}));
  show({...committedA, requestId: retry.requestId, revision: 6,
    articles: [{id: "same", title: "A", pages: ["A first", "Cancelled A"]}]}, b, idleA, idleB);
  assert.equal(text("reader-online-article-body"), "A committed");
  show({...retry, refresh: "cancelled"}, b, idleA, idleB);
  assert.equal(text(prefix + "refresh-state"), "Refresh cancelled");
}

function checkReaderOwnedResult() {
  ({receive, dispatch, tick} = mountReader());
  const a = {...cached, url: "local-feed:north/1"};
  const b = {
    ...cached, sourceId: "south", url: "local-feed:south/1",
    articles: [{id: "south-saved", title: "South", pages: ["South saved"]}],
  };
  const projectReview = (requestId?: string, reviewResult?: unknown, readerOwned = true) => {
    const row = requestId ? {...a, refresh: "refreshing" as const, requestId} : a;
    project({available: false, sources: [row, b], ...(readerOwned && {reviewResultOwner: "reader" as const}),
      ...(reviewResult === undefined ? {} : {reviewResult})}, {
      version: 1,
      sources: [
        requestId
          ? {sourceId: a.sourceId, url: a.url, phase: "refreshing", requestId}
          : {sourceId: a.sourceId, url: a.url, phase: "idle"},
        {sourceId: b.sourceId, url: b.url, phase: "idle"},
      ],
    });
    tick();
  };
  const result = (requestId: string, body: string) => ({
    sourceId: a.sourceId, sourceVersion: a.url, requestId, status: "succeeded",
    articles: [{id: "saved", title: "Reviewed", pages: [body]}],
  });
  const begin = (sequence: number) => {
    const requestId = "reader-review-" + sequence;
    click(prefix + "review", action("review_subscription", {requestId}));
    return requestId;
  };
  projectReview(undefined, undefined, false); // an already saved source from the old transport
  projectReview();
  click("reader-source-menu");
  click(prefix + "read-saved");

  const early = begin(1);
  click("reader-open-feed", {action: "open_feed"});
  projectReview(early);
  projectReview(undefined, result(early, "Unexpected old request after reselecting"));
  assert.equal(text("reader-online-article-body"), "Cached page");

  const cancelled = begin(2);
  projectReview(cancelled);
  click(prefix + "cancel", action("cancel_subscription_refresh", {requestId: cancelled}));
  projectReview(undefined, result(cancelled, "Unexpected cancelled result"));
  assert.equal(text("reader-online-article-body"), "Cached page");

  const revoked = begin(3);
  projectReview(revoked);
  click(prefix + "revoke", action("revoke_subscription"));
  projectReview(undefined, result(revoked, "Unexpected revoked result"));
  assert.equal(text("reader-online-article-body"), "Cached page");

  const switched = begin(4);
  projectReview(switched);
  click("reader-online-south-read-saved");
  projectReview(undefined, result(switched, "Unexpected old source"));
  assert.equal(text("reader-online-article-body"), "South saved");
  click(prefix + "read-saved");
  assert.equal(text("reader-online-article-body"), "Cached page");

  const accepted = begin(5);
  projectReview(accepted);
  projectReview(undefined, result(accepted, "Reader-owned result"));
  assert.equal(text("reader-online-article-body"), "Reader-owned result");
  assert.equal(text(prefix + "refresh-state"), "Refresh complete");
  projectReview(undefined, result(accepted, "Unexpected replay"));
  assert.equal(text("reader-online-article-body"), "Reader-owned result");
}

function checkReselectionAndDecline() {
  type ReviewRow = { sourceId: string; url: string } & (
    { phase: "idle" | "reviewing" | "declined" } | { phase: "refreshing"; requestId: string }
  );
  type PickerFrame = {
    articles: typeof articles;
    feed: typeof feed & { onlineSubscriptions: OnlineSubscriptions; resourceReview: {version: 1; sources: ReviewRow[]} };
  };
  type PickerReceipt = {
    first: PickerFrame; choosing: PickerFrame; selected: PickerFrame; reviewing: PickerFrame; declined: PickerFrame;
  };
  const source = (id: string) => ({...registered, sourceId: id, url: "local-feed:" + id + "/1", title: "same.rss"});
  const firstSource = source("prior");
  const secondSource = source("reselected");
  function pickerFrame(sources: OnlineSubscriptionSource[], pending = false,
    decision?: { sourceId: string; phase: "reviewing" | "declined" }): PickerFrame {
    return {articles, feed: {...feed, pending, onlineSubscriptions: {available: false, sources},
      resourceReview: {version: 1, sources: sources.map(({sourceId, url}) => ({
        sourceId, url, phase: sourceId === decision?.sourceId ? decision.phase : "idle",
      }))}}};
  }
  // The default is reproducible in the Reader suite. An offline producer
  // receipt can replay the unchanged Host picker completion in this same test.
  const recorded = process.env.CAVETTO_READER_PICKER_RECEIPT;
  const receipt: PickerReceipt = recorded ? JSON.parse(recorded) as PickerReceipt : {
    first: pickerFrame([firstSource]),
    choosing: pickerFrame([firstSource], true),
    selected: pickerFrame([firstSource, secondSource]),
    reviewing: pickerFrame([firstSource, secondSource], false, {sourceId: secondSource.sourceId, phase: "reviewing"}),
    declined: pickerFrame([firstSource, secondSource], false, {sourceId: secondSource.sourceId, phase: "declined"}),
  };
  const [prior] = receipt.first.feed.onlineSubscriptions.sources;
  assert.ok(prior);
  const newSource = receipt.selected.feed.onlineSubscriptions.sources.find(row => row.sourceId !== prior.sourceId);
  assert.ok(newSource);
  assert.equal(prior.title, newSource.title);
  assert.notEqual(prior.url, newSource.url);
  assert.equal(receipt.choosing.feed.pending, true);
  assert.equal(receipt.selected.feed.pending, false);
  assert.equal(receipt.declined.feed.resourceReview.sources.find(row => row.sourceId === newSource.sourceId)?.phase, "declined");
  const priorPrefix = "reader-online-" + encodeURIComponent(prior.sourceId) + "-";
  const newPrefix = "reader-online-" + encodeURIComponent(newSource.sourceId) + "-";
  const key = (row: OnlineSubscriptionSource) => "reader-subscription-v1:" + JSON.stringify([row.sourceId, row.url]);
  const original = {version: 1, sourceId: prior.sourceId, url: prior.url, revision: 9, articles: offline};
  const snapshots = new Map<string, unknown>([[key(prior), structuredClone(original)]]);
  const originalBytes = JSON.stringify([...snapshots]);
  const writes: string[] = [];
  ({receive, dispatch, tick} = mountReader((domain, method, payload) => {
    assert.equal(domain, "storage.app");
    const {key: id, value} = JSON.parse(payload) as {key: string; value?: unknown};
    if (method === "get") return {key: id, value: structuredClone(snapshots.get(id) ?? null)};
    assert.equal(method, "set");
    writes.push(id);
    snapshots.set(id, value);
    return {key: id, ok: true};
  }));

  function publish(frame: PickerFrame, active?: {sourceId: string; requestId: string}, reviewResult?: unknown) {
    const view = frame.feed;
    const sources = view.onlineSubscriptions.sources.map(row => row.sourceId === active?.sourceId
      ? {...row, refresh: "refreshing" as const, requestId: active.requestId} : row);
    const reviews = view.resourceReview.sources.map(row => row.sourceId === active?.sourceId
      ? {sourceId: row.sourceId, url: row.url, phase: "refreshing" as const, requestId: active.requestId} : row);
    receive({type: "state", value: {...frame, feed: {...view, subscriptionStorage: {version: 3, state: "granted"},
      resourceReview: {...view.resourceReview, sources: reviews},
      onlineSubscriptions: {...view.onlineSubscriptions, sources, reviewResultOwner: "reader",
        ...(reviewResult === undefined ? {} : {reviewResult})}}}});
    tick();
    assert.equal(JSON.parse(receive({type: "drain"})), null, "a state frame must not emit an action");
  }
  const result = (row: OnlineSubscriptionSource, requestId: string, body: string) => ({
    sourceId: row.sourceId, sourceVersion: row.url, requestId, status: "succeeded",
    articles: [{id: "reviewed", title: "Reviewed", pages: [body]}],
  });

  publish(receipt.first);
  click("reader-source-menu");
  click(priorPrefix + "read-saved");
  assert.equal(text("reader-online-article-body"), "Cached page");
  const previous = {sourceId: prior.sourceId, requestId: "reader-review-1"};
  click(priorPrefix + "review", {action: "review_subscription", ...previous});
  publish(receipt.first, previous);

  click("reader-open-feed", {action: "open_feed"});
  publish(receipt.choosing);
  assert.ok(disabled("reader-open-feed"));
  publish(receipt.selected);
  assert.ok(!disabled("reader-open-feed"));
  assert.ok(find(newPrefix + "review"), "the second selection must complete before old delivery");

  publish(receipt.selected, previous);
  assert.ok(!find(priorPrefix + "cancel"), "the old active frame must not restore Cancel refresh");
  publish(receipt.selected, undefined, result(prior, previous.requestId, "Old reselected result"));
  assert.equal(text("reader-online-article-body"), "Cached page");
  assert.equal(JSON.stringify([...snapshots]), originalBytes, "old body and revision 9 stay byte-equivalent");
  assert.deepEqual(writes, []);

  const refused = {sourceId: newSource.sourceId, requestId: "reader-review-2"};
  click(newPrefix + "review", {action: "review_subscription", ...refused});
  publish(receipt.declined);
  assert.equal(text(newPrefix + "review-state"), "Access declined");
  publish(receipt.selected, refused);
  assert.ok(!find(newPrefix + "cancel"), "refusal must retire the request before any active frame");
  publish(receipt.selected, undefined, result(newSource, refused.requestId, "Old refused result"));
  assert.equal(text("reader-online-article-body"), "Cached page");
  assert.deepEqual(writes, []);
  assert.equal(JSON.stringify([...snapshots]), originalBytes);

  publish(receipt.declined);
  const next = {sourceId: newSource.sourceId, requestId: "reader-review-3"};
  click(newPrefix + "review", {action: "review_subscription", ...next});
  publish(receipt.declined); // the previous denial may echo before this retry is approved
  publish(receipt.selected, next);
  assert.ok(!find(newPrefix + "cancel"), "an active frame without the new review cannot reopen a declined source");
  publish(receipt.reviewing);
  assert.equal(text(newPrefix + "review-state"), "Waiting for approval…");
  publish(receipt.selected, next);
  assert.ok(find(newPrefix + "cancel"), "only the new approved request becomes active");
  const accepted = result(newSource, next.requestId, "New source body");
  publish(receipt.selected, undefined, accepted);
  click(newPrefix + "read-saved");
  assert.equal(text("reader-online-article-body"), "New source body");
  const committed = {version: 1, sourceId: newSource.sourceId, url: newSource.url, revision: 1, articles: accepted.articles};
  const committedBytes = JSON.stringify([[key(prior), original], [key(newSource), committed]]);
  assert.equal(JSON.stringify([...snapshots]), committedBytes);
  assert.deepEqual(writes, [key(newSource)]);
  publish(receipt.selected, undefined, result(newSource, next.requestId, "Duplicate result"));
  assert.equal(text("reader-online-article-body"), "New source body");
  assert.equal(JSON.stringify([...snapshots]), committedBytes);
  assert.deepEqual(writes, [key(newSource)]);
  console.log("Reader same-file reselection and explicit decline: revisions 9 / 1, writes 0 / 1, picker=" +
    (recorded ? "recorded Host fixture" : "compiled fixture"));
}

if (process.argv.includes("--reselection")) {
  checkReselectionAndDecline();
  process.exit(0);
}
checkResourceReviewResults();
checkReaderOwnedResult();
checkReselectionAndDecline();
if (process.argv.includes("--resource-review-results")) {
  console.log("Reader v1 result matching and source isolation passed (compiled component)");
  process.exit(0);
}
({receive, dispatch, tick} = mountReader());

update();
click("reader-source-menu");
assert.match(text("reader-online-unavailable"), /unavailable/);
assert.ok(!find(prefix + "refresh"));
assert.equal(text("article-body"), "Local page");

update(cached, false);
assert.match(text("reader-online-unavailable"), /unavailable/);
assert.equal(text(prefix + "saved"), "1 saved articles");
assert.ok(!find(prefix + "review"));

update(cached, true);
assert.ok(!find(prefix + "review"), "a legacy available flag cannot enable resource review");
click(prefix + "review");
click(prefix + "read-saved");
assert.equal(text("reader-online-article-body"), "Cached page");

update({...cached, authorization: "authorized"}, true);
assert.match(text("reader-online-unavailable"), /unavailable/);
assert.ok(!find(prefix + "refresh"), "legacy authorization cannot enable ordinary refresh");
click(prefix + "refresh");
assert.equal(text("reader-online-article-body"), "Cached page");

const secondCached: OnlineSubscriptionSource = {
  ...cached, sourceId: "south", title: "South", url: "https://example.invalid/south",
  articles: [
    {...offline[0]!, pages: ["Second source cached page"]},
    {id: "another", title: "Second saved article", pages: ["Second source other cached page"]},
  ],
};
const caches = {available: false, sources: [cached, secondCached]};
const firstReview = {sourceId: cached.sourceId, url: cached.url, phase: "idle"};
const secondReview = {sourceId: secondCached.sourceId, url: secondCached.url, phase: "idle"};
const projectReview = (...rows: unknown[]) => {
  project(caches, {version: 1, sources: rows});
  tick();
  assert.equal(JSON.parse(receive({type: "drain"})), null, "a review projection cannot start an action");
};

assert.equal(readResourceReview({version: 1, sources: [firstReview]}, undefined), undefined);
assert.equal(readResourceReview({version: 2, sources: [firstReview]}, readerResourceReviewDeclaration), undefined);
project(caches, {version: 2, sources: [firstReview, secondReview]});
tick();
assert.match(text("reader-online-unavailable"), /unavailable/);
click(prefix + "refresh");
click(prefix + "review");
assert.equal(text("reader-online-article-body"), "Cached page");
projectReview(firstReview, {...firstReview, phase: "declined"});
assert.match(text("reader-online-unavailable"), /unavailable/, "duplicate source review states are ambiguous");
projectReview({...firstReview, phase: "refreshing"}, secondReview);
assert.match(text("reader-online-unavailable"), /unavailable/, "an active read needs a request ID");
projectReview({...firstReview, url: secondCached.url}, secondReview);
assert.ok(!find(prefix + "review"), "review support from a different resource cannot enable North");
click(prefix + "review");

projectReview(firstReview, secondReview);
const oldReview = node(prefix + "review")[0];
click(prefix + "review", action("review_subscription"));
projectReview({...firstReview, phase: "reviewing"}, secondReview);
assert.equal(text(prefix + "review-state"), "Waiting for approval…");
assert.ok(!find(prefix + "confirm"), "approval belongs to the Host dialog");
click(prefix + "confirm");
click(prefix + "review", null, oldReview);
projectReview({...firstReview, phase: "declined"}, secondReview);
assert.equal(text(prefix + "review-state"), "Access declined");
assert.ok(!find("reader-online-unavailable"), "declining one resource is not a Host support error");
click(prefix + "refresh");
assert.equal(text("reader-online-article-body"), "Cached page");
assert.ok(find("reader-online-south-review"), "the declined source must not borrow or block the other source");
click("reader-online-south-read-saved");
assert.equal(text("reader-online-article-body"), "Second source cached page");
assert.equal(text("reader-online-south-saved"), "2 saved articles");
click("reader-online-next-article");
assert.equal(text("reader-online-article-body"), "Second source other cached page");
click(prefix + "read-saved");
assert.equal(text("reader-online-article-body"), "Cached page");

click(prefix + "review", action("review_subscription"));
projectReview({...firstReview, phase: "refreshing", requestId: "request-1"}, secondReview);
const oldCancel = node(prefix + "cancel")[0];
click(prefix + "cancel", action("cancel_subscription_refresh", {requestId: "request-1"}));
projectReview({...firstReview, phase: "refreshing", requestId: "request-2"}, secondReview);
click(prefix + "cancel", null, oldCancel);
click(prefix + "cancel", action("cancel_subscription_refresh", {requestId: "request-2"}));
projectReview(firstReview, secondReview);
assert.ok(!find(prefix + "cancel"));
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
  // Also exercise the existing cache reducer with independent Host review states.
  const sources = rows.map(row => ({
    sourceId: row.sourceId, url: row.url,
    ...(row.authorization === "authorized" && row.refresh === "refreshing" && row.requestId
        ? {phase: "refreshing", requestId: row.requestId}
        : {phase: row.authorization === "reviewing" ? "reviewing" : "idle"}),
  }));
  project({available, sources: rows}, available ? {version: 1, sources} : undefined);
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
click(prefix + "review", action("review_subscription"));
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
click(prefix + "review", action("review_subscription"));
sources([failing, south]);
sources([{...updated(failing, 12, "Failed write"), refresh: "failed"}, south]);
assert.equal(text(prefix + "refresh-state"), "Refresh failed");
assert.equal(text(offlineBody), "North updated");

const cancelling: OnlineSubscriptionSource = {...committed, refresh: "refreshing", requestId: "north-cancel"};
click(prefix + "review", action("review_subscription"));
sources([cancelling, south]);
click(prefix + "cancel", action("cancel_subscription_refresh", {requestId: "north-cancel"}));
sources([updated(cancelling, 90, "Cancelled late result"), south]);
assert.equal(text(offlineBody), "North updated");
sources([{...cancelling, refresh: "cancelled"}, south]);
assert.equal(text(prefix + "refresh-state"), "Refresh cancelled");

const revoking: OnlineSubscriptionSource = {...committed, refresh: "refreshing", requestId: "north-revoke"};
click(prefix + "review", action("review_subscription"));
sources([revoking, south]);
click(prefix + "revoke", action("revoke_subscription"));
sources([updated(revoking, 99, "Revoked late result"), south]);
assert.equal(text(offlineBody), "North updated");
const revoked: OnlineSubscriptionSource = {...north, authorization: "unauthorized"};
sources([revoked, south]);
assert.ok(!find(prefix + "refresh"));
click(prefix + "review", action("review_subscription"));
sources([{...revoked, authorization: "reviewing", reviewId: "regrant"}, south]);
click(prefix + "confirm");
sources([north, south]);
sources([updated(revoking, 99, "Old grant result"), south]);
assert.equal(text(offlineBody), "North updated");

// A subsequent revocation must not forget an earlier cancelled refresh.
sources([cancelling, south]);
sources([updated(cancelling, 90, "Replayed cancelled result"), south]);
assert.equal(text(offlineBody), "North updated", "replaying progress must not revive a cancelled refresh");
assert.equal(text(prefix + "refresh-state"), "No refresh in progress");

click(prefix + "review", action("review_subscription"));
const currentRequest: OnlineSubscriptionSource = {...committed, refresh: "refreshing", requestId: "north-current"};
sources([currentRequest, south]);
const retiredRevoke = node(prefix + "revoke")[0];
click(prefix + "revoke", action("revoke_subscription"));
// Authorization and refresh are independent fields. A revocation can be
// reported with the last terminal refresh rather than the current request.
sources([{...cancelling, authorization: "unauthorized", refresh: "cancelled"}, south]);
assert.ok(find(prefix + "review"), "revocation must require a new review");
assert.equal(text(offlineBody), "North updated");
assert.ok(!find(prefix + "refresh") && !find(prefix + "cancel") && !find(prefix + "revoke"));
assert.ok(!find(prefix + "refresh-state"), "a revoked source must not display the stale active refresh");
click(prefix + "revoke", null, retiredRevoke);
click(prefix + "review", action("review_subscription"));
sources([{...revoked, authorization: "reviewing", reviewId: "after-revoke"}, south]);
click(prefix + "confirm");
sources([north, south]);

click(prefix + "review", action("review_subscription"));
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
click(prefix + "review", action("review_subscription"));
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

click(prefix + "review", action("review_subscription"));
const collisionRequest: OnlineSubscriptionSource = {...deduplicated, refresh: "refreshing", requestId: "north-collision"};
sources([collisionRequest, south]);
sources([{...collisionRequest, refresh: "succeeded", revision: 14,
  articles: [repeated, {...repeated, pages: ["North 1", "Conflicting article"]}]}, south]);
assert.equal(text(prefix + "refresh-state"), "Refresh failed", "a rejected North result must settle its request");
assert.ok(!find("reader-online-unavailable"), "a rejected result must not disable other sources");
assert.equal(text(prefix + "saved"), "2 saved articles");
assert.equal(text(offlineBody), "North deduplicated", "a conflicting duplicate must preserve the previous article and page");
assert.equal(disabled(southPrefix + "review"), false);
click(southPrefix + "read-saved");
assert.equal(text(offlineBody), "South 1");
click(prefix + "read-saved");
assert.equal(text(offlineBody), "North deduplicated");
click(prefix + "review", action("review_subscription"));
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
