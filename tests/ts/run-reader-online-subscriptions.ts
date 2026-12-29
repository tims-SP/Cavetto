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

function project(onlineSubscriptions?: OnlineSubscriptions, resourceReview?: unknown) {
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

  // A site decision belongs to resourceRecords. A legacy row carrying
  // this extra field must not reset the merge or replace saved content.
  show({...a, site:"allowed"}, b, idleA, idleB);
  assert.ok(!find(prefix + "site"));
  show({...a, refresh:"succeeded", requestId:"unobserved", revision:9,
    articles:[{id:"same", title:"A", pages:["Unexpected"]}]}, b, idleA, idleB);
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
  // A malformed peer must not consume a request that the Host still confirms.
  show(pendingA, {...pendingB, requestId:null}, refreshingA, refreshingB);
  assert.equal(text("reader-online-article-body"), "A saved");
  assert.equal(text(prefix + "refresh-state"), "Refreshing…");
  click("reader-online-south-read-saved");
  show(a, b, refreshingA, refreshingB);
  assert.equal(text("reader-online-article-body"), "B saved");
  assert.equal(text("reader-online-south-refresh-state"), "Refreshing…", "an old idle row cannot retire a live request");
  click(prefix + "read-saved");
  assert.equal(text("reader-online-article-body"), "A saved");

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
  show(committedA, b, idleA, idleB);
  assert.equal(text("reader-online-south-refresh-state"), "No refresh in progress");
  show(committedA, pendingB, idleA, refreshingB);
  show(committedA, {...pendingB, refresh: "succeeded", revision: 8,
    articles: [{id: "same", title: "B", pages: ["Late B"]}]}, idleA, idleB);
  assert.equal(text("reader-online-article-body"), "B saved", "an idle row cannot reopen a failed request");
  assert.equal(text("article-body"), "Local page");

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

  // The previous failed refresh must not replace an in-flight retry, even
  // when its old review and progress are redelivered together.
  const restarted = {...pendingB, requestId: "request-b-retry"};
  const reviewingRetry = {...refreshingB, requestId: restarted.requestId};
  show(committedA, restarted, idleA, reviewingRetry);
  show(committedA, pendingB, idleA, refreshingB);
  show(committedA, {...pendingB, refresh: "succeeded", revision: 9,
    articles: [{id: "same", title: "B", pages: ["Replayed B"]}]}, idleA, idleB);
  click("reader-online-south-read-saved");
  assert.equal(text("reader-online-article-body"), "B saved");
  assert.equal(text("reader-online-south-refresh-state"), "Refreshing…");
  show(committedA, {...restarted, refresh: "failed"}, idleA, idleB);
  assert.equal(text("reader-online-south-refresh-state"), "Refresh failed");
  click(prefix + "read-saved");
  assert.equal(text("reader-online-article-body"), "A committed");

  // South was read but never paged. New stories arriving ahead of that
  // first article must not change what the reader returns to.
  const refresh = {...pendingB, requestId:"south-reordered"};
  show(committedA, refresh, idleA, {...refreshingB, requestId:refresh.requestId});
  const reordered = {...refresh, refresh:"succeeded" as const, revision:8,
    articles:[{id:"front", title:"New arrival", pages:["New arrival"]}, ...b.articles]};
  show(committedA, reordered, idleA, idleB);
  assert.equal(text("reader-online-south-saved"), "2 saved articles");
  click("reader-online-south-read-saved");
  assert.equal(text("reader-online-article-body"), "B saved");
  click("reader-online-previous-article");
  assert.equal(text("reader-online-article-body"), "New arrival");
  click("reader-online-close-reading");
  click("reader-online-south-read-saved");
  assert.equal(text("reader-online-article-body"), "New arrival");

  // The result and review tables can advance independently. A delayed review
  // cannot cancel the previous request or keep its successor waiting forever.
  const lagging = {...refreshingB, requestId: refresh.requestId};
  const current = {...refresh, requestId: "south-current"};
  const active = {...refreshingB, requestId: current.requestId};
  const story = {id: "front", title: "Current", pages: ["Current article"]};
  const result = {...current, refresh: "succeeded" as const, revision: 9, articles: [story]};
  show(committedA, current, idleA, active);
  const cancel = node("reader-online-south-cancel")[0];
  show(committedA, result, idleA, lagging);
  assert.equal(text("reader-online-article-body"), "Current article");
  assert.equal(text("reader-online-south-refresh-state"), "Refresh complete");
  assert.ok(!find("reader-online-south-cancel") && !find("reader-online-south-revoke"));
  click("reader-online-south-cancel", null, cancel);
  show(committedA, {...result, revision: 10, articles: b.articles}, idleA, lagging);
  assert.equal(text("reader-online-article-body"), "Current article", "the request settles only once");
  assert.ok(!find("reader-online-south-cancel"));
  show(committedA, result, idleA, idleB);
  click("reader-online-south-review", {action: "review_subscription", sourceId: b.sourceId});

  const conflicting = {...current, requestId: "south-conflicting"};
  show(committedA, conflicting, idleA, {...active, requestId: conflicting.requestId});
  show(committedA, {...conflicting, refresh: "succeeded", revision: 10,
    articles: [story, {...story, pages: ["Different article"]}]}, idleA, active);
  assert.equal(text("reader-online-south-refresh-state"), "Refresh failed");
  assert.equal(text("reader-online-article-body"), "Current article");
  assert.ok(!find("reader-online-south-cancel"));

  for (const refresh of ["succeeded", "failed", "cancelled"] as const) {
    const requestId = "south-terminal-" + refresh;
    const review = {...active, requestId};
    show(committedA, {...current, requestId}, idleA, review);
    const held = node("reader-online-south-cancel")[0];
    show(committedA, {...result, requestId, refresh, revision: 11}, idleA, review);
    assert.ok(!find("reader-online-south-cancel"), "a terminal result retires its own cancel action");
    click("reader-online-south-cancel", null, held);
  }
}

function checkRegisteredDirectory() {
  const url = registered.url;
  const selected = {url, title: "News", folder: ""};
  const item = {sourceId:"north", url, site:"required", snapshot:null};
  function show(record: unknown, review: Record<string,unknown> = {phase:"idle"}, entries = [selected]) {
    receive({type:"state", value:{articles, feed:{...feed,
      opml:{available:true, catalog:{version:1, entries}},
      resourceReview:{version:1, sources:[{sourceId:"north",url,...review}]},
      resourceRecords:{version:1, entries:[record]},
    }}});
    tick();
  }
  const story = {id:"article", title:"Autumn", text:"山".repeat(319) + "🌤第二页", link:""};
  const event = {sourceId:"north", url, requestId:"read-1", document:{stories:[story]}};
  function prepare(fields: Record<string,unknown> = {}) {
    return JSON.parse(receive({type:"prepare_resource",value:{...event, ...fields}}));
  }
  show(item);
  click("reader-source-menu");
  assert.ok(find(prefix+"site"), "a confirmed address should offer site review");
  assert.ok(!find(prefix+"review"));
  click(prefix+"site", {action:"review_subscription_site",sourceId:"north",allow:true});
  assert.equal(prepare(), null);
  const allowed = {...item,site:"allowed"};
  show(allowed);
  click(prefix+"site", {action:"review_subscription_site",sourceId:"north",allow:false});
  click(prefix+"review", action("review_subscription"));
  assert.equal(prepare(), null);
  show(allowed, {phase:"refreshing",requestId:"read-1"});
  assert.equal(prepare({sourceId:"other"}), null);
  assert.equal(prepare({url:url+"?changed"}), null);
  assert.equal(prepare({requestId:"old"}), null);
  assert.equal(prepare({document:{stories:[]}}), null);
  assert.equal(prepare({document:{stories:[story, {...story,text:"different"}]}}), null);
  const snapshot = prepare();
  assert.deepEqual(snapshot, {version:1,url,revision:1,articles:[
    {id:"article",title:"Autumn",pages:["山".repeat(319)+"🌤","第二页"]},
  ]});
  const done = {...allowed, snapshot, result:"succeeded", requestId:"read-1"};
  show(done);
  assert.equal(prepare(), null, "only a pending request can prepare content");
  click(prefix+"read-saved");
  assert.equal(text("reader-online-article-title"), "Autumn");
  click("reader-online-next-page");
  assert.equal(text("reader-online-article-body"), "第二页");
  show({...allowed, snapshot}, {phase:"refreshing",requestId:"read-2"});
  assert.equal(prepare({requestId:"read-2"}).revision, 2);
  click(prefix+"cancel", action("cancel_subscription_refresh",{requestId:"read-2"}));
  assert.equal(prepare({requestId:"read-2"}), null);
  show({...item,snapshot});
  assert.equal(text("reader-online-article-body"), "第二页", "revoking network permission keeps the private copy");
  show({...item,snapshot:{...snapshot,url:url+"?other"}});
  assert.ok(!find(prefix+"read-saved") && !find("reader-online-article-body"));
  show(done, {phase:"idle"}, []);
  assert.ok(!find(prefix+"review") && !find(prefix+"read-saved"));
  show(done, {phase:"idle",url:url+"?new"});
  assert.ok(!find(prefix+"read-saved"));
  show(done);
  click(prefix+"read-saved");
  assert.equal(text("reader-online-article-title"), "Autumn");
  show(done, {phase:"idle"}, [selected, selected]);
  assert.ok(!find(prefix+"review"), "ambiguous directory rows are not actionable");
  assert.ok(!find(prefix+"site") && !find(prefix+"read-saved"));
  assert.ok(!find("reader-online-article-body"), "a previously open copy must also disappear");
  assert.equal(text("article-body"), "Local page");
  ({receive, dispatch, tick} = mountReader());
  const newId = "reopened";
  receive({type:"state", value:{articles, feed:{...feed,
    opml:{available:true, catalog:{version:1, entries:[selected]}},
    resourceReview:{version:1,sources:[{sourceId:newId,url,phase:"idle"}]},
    resourceRecords:{version:1,entries:[{...item,sourceId:newId,snapshot}]},
  }}});
  tick();
  click("reader-source-menu");
  assert.ok(!find(prefix+"read-saved"));
  click("reader-online-reopened-read-saved");
  assert.equal(text("reader-online-article-title"), "Autumn");
  show({...item,snapshot:null});
  assert.ok(!find("reader-online-article-title") && !find(prefix+"read-saved"));
}

function checkSubscriptionUpdate() {
  function show(upgrade: "available" | "confirm", upgradeTo?: number) {
    receive({type:"state", value:{articles, feed:{...feed, upgrade, upgradeTo,
      opml:{available:true, catalog:{version:1, entries:[]}}}}});
    tick();
  }
  show("available", 3);
  click("reader-source-menu");
  assert.ok(find("reader-open-feed"), "a v2 user can decline and still choose files");
  assert.ok(!find("reader-online-unavailable"), "an offered upgrade is not a Host support error");
  assert.ok(find("reader-open-opml") && !find("reader-export-opml"), "an empty directory can import but has nothing to export");
  assert.ok(!find("reader-feed-upgrade"));
  click("reader-subscriptions-upgrade", {action:"review_subscription_update"});
  show("confirm", 3);
  assert.ok(!find("reader-feed-confirm") && !find("reader-open-feed"));
  assert.match(text("reader-feed-policy"), /private|offline/i);
  assert.match(text("reader-feed-policy"), /Board/);
  assert.match(text("reader-feed-policy"), /each (read|refresh|request)/i);
  click("reader-feed-cancel", {action:"cancel_feed_update"});
  show("available", 3);
  click("reader-subscriptions-upgrade", {action:"review_subscription_update"});
  show("confirm", 3);
  click("reader-subscriptions-confirm", {action:"confirm_subscription_update"});
  assert.equal(text("article-body"), "Local page");
  show("available");
  assert.ok(!find("reader-subscriptions-upgrade"));
  click("reader-feed-upgrade", {action:"review_feed_update"});
  show("confirm");
  click("reader-feed-confirm", {action:"confirm_feed_update"});
}

function checkAllSaved() {
  const entries = ["north", "south"].map(name => ({
    url:"https://example.invalid/" + name, title:name, folder:"",
  }));
  function show(names: string[], busy = false) {
    const sources = names.map(sourceId => ({sourceId, url:"https://example.invalid/" + sourceId,
      ...(busy && sourceId === "north" ? {phase:"refreshing", requestId:"active"} : {phase:"idle"})}));
    receive({type:"state", value:{articles,feed:{...feed,
      opml:{available:true, catalog:{version:1, entries}},
      resourceReview:{version:1,sources},
      resourceRecords:{version:1, entries:sources.map(({sourceId, url}) => ({
        sourceId, url, site:"allowed", snapshot:{version:1,url,revision:1,articles:[0,1,2].map(index => ({
          id:"post-" + index, title:"Shared " + index, pages:[sourceId + index, sourceId + index + " end"],
        }))},
      }))},
    }}});
    tick();
  }
  show(["north","south"]);
  click("reader-source-menu");
  const list = "reader-all-saved-";
  const body = "reader-online-article-body";
  assert.match(text(list + "pick-0"), /north.*Shared 0/);
  assert.match(text(list + "pick-1"), /south.*Shared 0/);
  click(list + "later");
  click(list + "pick-5");
  assert.equal(text(body), "south2");
  click("reader-online-next-page");
  assert.equal(text(body), "south2 end");
  // Both sources publish post-2 with the same title. Only south advanced.
  click(list + "pick-4");
  assert.equal(text(body), "north2");
  click(list + "pick-5");
  assert.equal(text(body), "south2 end");
  click(list + "earlier");
  click(list + "pick-1");
  assert.equal(text(body), "south0");
  click(list + "pick-0");
  assert.equal(text(body), "north0");
  dispatch({publicId:list + "search",eventType:"input",value:"south",inputEpoch:301});
  tick();
  assert.ok(!find(list + "pick-2"));
  click(list + "pick-5");
  assert.equal(text(body), "south2 end");
  click(list + "clear");
  show(["north","south"], true);
  assert.ok(disabled("reader-online-south-review") && disabled("reader-online-south-site"));
  assert.ok(!disabled(prefix+"cancel"));
  click(prefix+"cancel", action("cancel_subscription_refresh", {requestId:"active"}));
  show(["north","south"]);
  click(list + "earlier");
  const stale = node(list + "pick-0")[0];
  show(["south","north"]);
  click(list + "earlier");
  click(list + "pick-0", null, stale);
  assert.equal(text(body), "south2 end");
  show(["north"]);
  assert.ok(!find(body));
  assert.equal(text("article-body"), "Local page");
}

checkAllSaved();
({receive, dispatch, tick} = mountReader());
checkRegisteredDirectory();
({receive, dispatch, tick} = mountReader());
checkSubscriptionUpdate();
({receive, dispatch, tick} = mountReader());
checkResourceReviewResults();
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

const oldGrant: OnlineSubscriptionSource = {...authorized, refresh: "refreshing", requestId: "old-grant"};
update(oldGrant);
update({...cached, refresh: "cancelled", requestId: "unrelated"});
update(oldGrant);
update({...oldGrant, refresh: "succeeded", revision: 2,
  articles: [{...offline[0]!, pages: ["Revoked response"]}]});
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
