// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
// Reader cache boundary only. The data port tracks calls from the application.
import assert from "node:assert/strict";
import { readSubscriptionCache, withSubscriptionCache } from "../../apps/foundation/reader-subscription-cache.ts";
import { mergeOnlineSubscriptions, type OnlineSubscriptionSource, type OnlineSubscriptionState } from "../../apps/foundation/reader-online-subscriptions.ts";
import type { ResourceReviewSource } from "../../apps/foundation/reader-resource-review.ts";
import type { JsonValue, StorageResult } from "../../packages/cavetto-sdk/src/storage.ts";

const records = new Map<string, JsonValue>();
let reads = 0, writes = 0, failWrite = false;
const port = {
  get(key: string): StorageResult<unknown> {
    reads++;
    return {ok: true, value: records.get(key) ?? null};
  },
  set(key: string, value: JsonValue): StorageResult<void> {
    if (failWrite) return {ok: false, code: "STORAGE_ERROR"};
    writes++;
    records.set(key, JSON.parse(JSON.stringify(value)));
    return {ok: true, value: undefined};
  },
};

function registered(sourceId: string): OnlineSubscriptionSource {
  return {sourceId, title: sourceId, url: `https://example.invalid/${sourceId}`, authorization: "unauthorized",
    reviewId: null, refresh: "idle", requestId: null, revision: null, articles: []};
}
function active(source: OnlineSubscriptionSource, requestId: string): OnlineSubscriptionSource {
  return {...source, refresh: "refreshing", requestId};
}
function success(source: OnlineSubscriptionSource, revision: number, body: string): OnlineSubscriptionSource {
  return {...source, refresh: "succeeded", revision, articles: [{id: "same-article", title: "Same title", pages: [body]}]};
}
function reviewRows(...rows: OnlineSubscriptionSource[]): ReadonlyMap<string, ResourceReviewSource> {
  return new Map(rows.map(({sourceId, url, refresh, requestId}) => [sourceId,
    refresh === "refreshing" && requestId ? {sourceId, url, phase: "refreshing", requestId} : {sourceId, url, phase: "idle"}]));
}

const a = registered("a"), b = registered("b");
const aRequest = active(a, "request-a"), bRequest = active(b, "request-b");
const aDone = success(aRequest, 1, "Source A body"), bDone = success(bRequest, 1, "Source B body");
const idle = reviewRows(a, b), pending = reviewRows(aRequest, bRequest);
const consent = {version: 3, state: "granted"};
const retired = new Map<string, ReadonlySet<string>>();
const frame = (...sources: OnlineSubscriptionSource[]) => ({available: false, sources});
const merge = (before: OnlineSubscriptionState | undefined, rows: ReturnType<typeof frame>, reviews = idle) =>
  mergeOnlineSubscriptions(before, rows, retired, reviews);

const initial = merge(undefined, frame(a, b));
const refreshing = merge(initial, frame(aRequest, bRequest), pending);
const unmatched = merge(refreshing, frame({...aDone, requestId: bRequest.requestId}, {...bDone, url: a.url}));
readSubscriptionCache(consent, unmatched, idle, port);
assert.equal(writes, 0, "foreign request and registration must never reach storage");

const completed = merge(unmatched, frame(aDone, bDone));
for (const absent of [undefined, {version: 2, state: "granted"}, {version: 3}, {version: 3, state: "denied"}]) {
  const before = reads;
  assert.equal(readSubscriptionCache(absent, completed, idle, port).size, 0);
  assert.equal(reads, before, "no private reads without v3 native storage consent");
}
assert.equal(writes, 0);
readSubscriptionCache(consent, completed, idle, port);
assert.equal(writes, 2);

const reopened = merge(undefined, frame(a, b));
const restored = readSubscriptionCache(consent, reopened, idle, port);
const visible = withSubscriptionCache(consent, reopened, idle, restored);
assert.deepEqual(visible.sources.map(source => [source.sourceId, source.articles[0]?.pages[0]]),
  [["a", "Source A body"], ["b", "Source B body"]]);
assert.equal(writes, 2, "reopening must not publish new writes");

const replacement = {...a, url: "https://example.invalid/replacement"};
const changed = merge(undefined, frame(replacement, b), reviewRows(replacement, b));
const changedCache = readSubscriptionCache(consent, changed, reviewRows(replacement, b), port);
assert.ok(!changedCache.has("a"), "reusing a source ID cannot expose the previous address");
assert.equal(changedCache.get("b")?.articles[0]?.pages[0], "Source B body");

const cancelled = active(a, "cancelled-a");
const beforeCancel = merge(reopened, frame(cancelled, b), reviewRows(cancelled, b));
retired.set("a", new Set(["cancelled-a"]));
readSubscriptionCache(consent, merge(beforeCancel, frame(success(cancelled, 2, "Late body"), b)), idle, port);
assert.equal(writes, 2);

const retry = active(a, "retry-a");
const beforeRetry = merge(reopened, frame(retry, b), reviewRows(retry, b));
const invalid = {...success(retry, 2, "First"), articles: [...success(retry, 2, "First").articles,
  {id: "same-article", title: "Same title", pages: ["Collision"]}]};
readSubscriptionCache(consent, merge(beforeRetry, frame(invalid, b)), idle, port);
assert.equal(writes, 2, "conflicting duplicate content cannot enter storage");

failWrite = true;
const failed = readSubscriptionCache(consent, merge(beforeRetry, frame(success(retry, 2, "New A"), b)), idle, port);
assert.equal(failed.get("a")?.articles[0]?.pages[0], "Source A body");
assert.equal(failed.get("b")?.articles[0]?.pages[0], "Source B body");

const revoked = {version: 3, state: "revoked"};
const beforeRevokeReads = reads;
assert.equal(readSubscriptionCache(revoked, reopened, idle, port).size, 0);
assert.equal(reads, beforeRevokeReads);
assert.equal(withSubscriptionCache(revoked, reopened, idle, restored), reopened);
assert.deepEqual(readSubscriptionCache(consent, reopened, idle, port), restored);
assert.equal(writes, 2);
failWrite = false;
const appIntent = {sourceId: a.sourceId, sourceVersion: a.url, requestId: "app-result-a"};
const appActive = active(a, appIntent.requestId);
const appPending = mergeOnlineSubscriptions(reopened,
  {...frame(appActive, b), reviewResultOwner: "reader"}, retired, reviewRows(appActive, b),
  {intent: appIntent, savedRevisions: restored});
const appResult = {...appIntent, status: "succeeded",
  articles: [{id: "same-article", title: "App review", pages: ["Reader committed body"]}],
};
const settle = (state: OnlineSubscriptionState, reviewResult: unknown, intent = appIntent) =>
  mergeOnlineSubscriptions(state, {...frame(a, b), reviewResult}, retired, idle, {intent, savedRevisions: restored});
for (const rejected of [
  {...appResult, sourceId: b.sourceId},
  {...appResult, sourceVersion: "local-feed:a/replaced"},
  {...appResult, requestId: "older-request"},
  {...appResult, revision: 500},
]) {
  const next = settle(appPending, rejected);
  readSubscriptionCache(consent, next, idle, port);
  assert.equal(next.reviewRequests?.get(a.sourceId)?.requestId, appIntent.requestId);
  assert.equal(writes, 2, "an unrelated or malformed result must not write");
}
const legacy = mergeOnlineSubscriptions(undefined, {...frame(a, b), reviewResult: appResult}, retired);
assert.equal(legacy.sources[0]?.revision, null, "a legacy frame may not enable local result handling");
const legacyEcho = mergeOnlineSubscriptions(appPending, frame(success(appActive, 500, "Host echo"), b),
  retired, idle, {intent: appIntent});
assert.equal(legacyEcho.sources[0]?.revision, null, "a legacy echo may not advance the opted-in Reader");
assert.equal(legacyEcho.committedSources?.size, 0);

const appCommitted = settle(legacyEcho, appResult);
assert.equal(appCommitted.sources[0]?.revision, 2, "Reader advances from the stored revision");
assert.equal(appCommitted.sources[0]?.articles[0]?.pages[0], "Reader committed body");
assert.equal(appCommitted.committedSources?.size, 1);
readSubscriptionCache(consent, appCommitted, idle, port);
assert.equal(writes, 3);
const replay = settle(appCommitted, appResult);
assert.equal(replay.committedSources?.size, 0);
assert.equal(replay.sources[0]?.revision, 2);
readSubscriptionCache(consent, replay, idle, port);
assert.equal(writes, 3, "the same terminal result must not commit twice");

const cancelledIntent = {...appIntent, requestId: "app-cancelled"};
const nextActive = active(a, cancelledIntent.requestId);
const nextPending = mergeOnlineSubscriptions(appCommitted, frame(nextActive, b), retired, reviewRows(nextActive, b),
  {intent: cancelledIntent});
retired.set(a.sourceId, new Set([cancelledIntent.requestId]));
const late = {...appResult, requestId: cancelledIntent.requestId, articles: [{id: "late", title: "Late", pages: ["Late"]}]};
const afterCancel = settle(nextPending, late, cancelledIntent);
readSubscriptionCache(consent, afterCancel, idle, port);
assert.equal(afterCancel.sources[0]?.articles[0]?.pages[0], "Reader committed body");
assert.equal(afterCancel.sources[0]?.revision, 2);
assert.equal(afterCancel.committedSources?.size, 0);
assert.equal(writes, 3, "a retired request may not overwrite the saved body");

const revokedIntent = {...appIntent, requestId: "app-revoked"};
const revokedActive = active(a, revokedIntent.requestId);
const beforeSourceRevoke = mergeOnlineSubscriptions(afterCancel, frame(revokedActive, b), retired, reviewRows(revokedActive, b),
  {intent: revokedIntent});
const afterSourceRevoke = mergeOnlineSubscriptions(beforeSourceRevoke, {...frame(a, b), reviewResult: {...late, ...revokedIntent}},
  retired, idle);
assert.equal(afterSourceRevoke.sources[0]?.revision, 2);
assert.equal(afterSourceRevoke.committedSources?.size, 0);
readSubscriptionCache(consent, afterSourceRevoke, idle, port);
assert.equal(writes, 3, "revocation without a current intent may not write");

const declined = new Map(idle).set(a.sourceId, {sourceId: a.sourceId, url: a.url, phase: "declined"});
const cold = mergeOnlineSubscriptions(undefined, {...frame(a, b), reviewResultOwner: "reader"}, retired, declined);
const privateCopy = readSubscriptionCache(consent, cold, declined, port);
assert.equal(privateCopy.get(a.sourceId)?.articles[0]?.pages[0], "Reader committed body");
assert.equal(privateCopy.get(b.sourceId)?.articles[0]?.pages[0], "Source B body");
assert.equal(writes, 3, "reopening after declining source access is read-only");

const bIntent = {sourceId: b.sourceId, sourceVersion: b.url, requestId: "new-b"};
const bLive = active(b, bIntent.requestId);
const concurrent = mergeOnlineSubscriptions(afterCancel, {...frame(a, bLive), reviewResult: late},
  retired, reviewRows(a, bLive), {intent: bIntent, savedRevisions: privateCopy});
assert.equal(concurrent.reviewRequests?.get(b.sourceId)?.requestId, bIntent.requestId,
  "A's late result may not drop B's first active frame");
assert.equal(concurrent.sources[0]?.articles[0]?.pages[0], "Reader committed body");
readSubscriptionCache(consent, concurrent, reviewRows(a, bLive), port);
assert.equal(writes, 3);
const bResult = {...appResult, ...bIntent, articles: [{id: "new-b-body", title: "B", pages: ["B committed body"]}]};
const bCommitted = mergeOnlineSubscriptions(concurrent, {...frame(a, b), reviewResult: bResult},
  retired, idle, {intent: bIntent, savedRevisions: privateCopy});
assert.equal(bCommitted.sources[1]?.articles[0]?.pages[0], "B committed body");
assert.equal(bCommitted.sources[0]?.articles[0]?.pages[0], "Reader committed body");
readSubscriptionCache(consent, bCommitted, idle, port);
assert.equal(writes, 4, "only B's current result may write");
console.log("Reader source cache permission projection, request matching and reopen isolation passed (TS data port)");
