// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
// Reader cache boundary only. The data port tracks calls from the application.
import assert from "node:assert/strict";
import { readSubscriptionCache, withSubscriptionCache } from "../../apps/foundation/reader-subscription-cache.ts";
import { mergeOnlineSubscriptions, type OnlineSubscriptionSource, type OnlineSubscriptionState } from "../../apps/foundation/reader-online-subscriptions.ts";
import type { ResourceReviewSource } from "../../apps/foundation/reader-resource-review.ts";
import type { JsonValue, StorageResult } from "../../packages/cavetto-sdk/src/storage.ts";

const records = new Map<string, JsonValue>();
let reads = 0, writes = 0, failWrite = false;
let writeAttempts = 0;
const port = {
  get(key: string): StorageResult<unknown> {
    reads++;
    return {ok: true, value: records.get(key) ?? null};
  },
  set(key: string, value: JsonValue): StorageResult<void> {
    writeAttempts++;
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

const unsaved = merge(beforeRetry, frame(success(retry, 2, "New A"), b));
failWrite = true;
const failed = readSubscriptionCache(consent, unsaved, idle, port);
assert.deepEqual([writeAttempts, writes], [3, 2], "revision 2 reached storage but was not saved");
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
const freshRequest = active(a, "fresh-a");
const refreshingAgain = merge(unsaved, frame(freshRequest, b), reviewRows(freshRequest, b));
const fresh = merge(refreshingAgain, frame(success(freshRequest, 3, "Fresh A"), b));
const beforeFresh = reads;
assert.equal(readSubscriptionCache(revoked, fresh, idle, port).size, 0);
assert.deepEqual([reads, writeAttempts, writes], [beforeFresh, 3, 2]);
const saved = readSubscriptionCache(consent, fresh, idle, port);
assert.deepEqual([writeAttempts, writes], [4, 3], "a new request can save after a failed write");
assert.equal(saved.get("a")?.articles[0]?.pages[0], "Fresh A");

// Replay the original commits so the storage guard sees the same write intent.
for (const replay of [fresh, unsaved]) {
  const cached = readSubscriptionCache(consent, replay, idle, port);
  assert.deepEqual([writeAttempts, writes], [4, 3], "equal and older revisions must not attempt a write");
  assert.equal(cached.get("a")?.revision, 3);
  assert.equal(cached.get("a")?.articles[0]?.pages[0], "Fresh A");
}

const restarted = mergeOnlineSubscriptions(undefined, frame(a, b), new Map(), idle);
const reloaded = readSubscriptionCache(consent, restarted, idle, port);
const contents = (state: OnlineSubscriptionState) => state.sources.map(({sourceId, revision, articles}) =>
  [sourceId, revision, articles.map(article => article.pages[0])]);
assert.deepEqual(contents(withSubscriptionCache(consent, restarted, idle, reloaded)),
  [["a", 3, ["Fresh A"]], ["b", 1, ["Source B body"]]]);
for (const state of [restarted, changed]) {
  const isolated = withSubscriptionCache(consent, state, reviewRows(replacement, b), reloaded);
  assert.deepEqual(contents(isolated), [["a", null, []], ["b", 1, ["Source B body"]]]);
}
assert.deepEqual([writeAttempts, writes], [4, 3]);
// An invalid response frame has no commit authority. Only a request still
// identified by the independent review can settle in a later valid frame.
const interrupted = active(a, "interrupted");
const activeReview = reviewRows(interrupted, b);
const inFlight = merge(restarted, frame(interrupted, b), activeReview);
const brokenPeer = {...b, revision: -1};
const malformed = frame(interrupted, brokenPeer);
const recovered = frame(success(interrupted, 4, "Recovered A"), b);
for (const reviews of [reviewRows(b), idle, reviewRows(active(a, "new-request"), b),
  reviewRows(active(replacement, "interrupted"), b)]) {
  const invalid = merge(inFlight, malformed, reviews);
  readSubscriptionCache(consent, merge(invalid, recovered), idle, port);
  assert.deepEqual([writeAttempts, writes], [4, 3], "a missing, changed or inactive review cannot restore a request");
}
for (const rejected of [
  {...interrupted, refresh: "failed" as const}, {...interrupted, refresh: "cancelled" as const},
  {...success(interrupted, 4, "Rejected"), refresh: "failed" as const, title: "Changed", authorization: "authorized" as const},
  {...success(interrupted, 4, "Conflict"), articles: invalid.articles},
  {...success(interrupted, 4, "Broken"), articles: invalid.articles, refresh: "failed" as const},
  {...success(interrupted, 4, "Broken"), articles: invalid.articles, refresh: "cancelled" as const},
]) {
  for (const reviews of [activeReview, idle]) {
    const gap = merge(inFlight, frame(rejected, brokenPeer), reviews);
    readSubscriptionCache(consent, merge(gap, recovered), idle, port);
    assert.deepEqual([writeAttempts, writes], [4, 3], "a malformed peer must not reopen a rejected result");
    const reset = merge(gap, frame(a, b), idle);
    assert.deepEqual(reset.sources[0], a, "an idle projection clears the rejected refresh status");
    const repeated = merge(reset, frame(interrupted, b), activeReview);
    const repeatedResult = merge(repeated, recovered);
    const snapshot = readSubscriptionCache(consent, repeatedResult, idle, port);
    assert.deepEqual([writeAttempts, writes], [4, 3], "idle must not make rejected progress writable again");
    assert.equal(snapshot.get("a")?.articles[0]?.pages[0], "Fresh A");
    assert.equal(repeated.reviewRequests?.has("a"), false);
    assert.equal(repeatedResult.committedSources?.size, 0);

    const replay = merge(gap, frame(interrupted, b), activeReview);
    const late = merge(replay, recovered);
    const kept = readSubscriptionCache(consent, late, idle, port);
    assert.deepEqual([writeAttempts, writes], [4, 3], "replaying a rejected request must not overwrite the cache");
    assert.equal(kept.get("a")?.revision, 3);
    assert.equal(kept.get("a")?.articles[0]?.pages[0], "Fresh A");
    assert.equal(replay.reviewRequests?.has("a"), false);
    const status = rejected.refresh === "cancelled" ? "cancelled" : "failed";
    assert.deepEqual(gap.sources[0], {...interrupted, refresh: status}, "only the rejection may cross the gap");
    assert.equal(late.sources[0]?.refresh, status);
    assert.deepEqual(contents(late), contents(inFlight));

    const next = active(a, "new-request");
    const resumed = merge(repeatedResult, frame(next, b), reviewRows(next, b));
    assert.equal(resumed.reviewRequests?.get("a")?.requestId, "new-request");
    assert.equal(merge(resumed, frame(success(next, 4, "Retry"), b)).committedSources?.size, 1);
    // Old progress and review can arrive together after a retry has started.
    for (const prior of [gap, reset]) {
      const retrying = merge(prior, frame(next, b), reviewRows(next, b));
      // The review can lag behind progress. A terminal failure of this retry
      // still counts, even when another source made the batch unreadable.
      for (const refresh of ["cancelled", "failed"] as const) {
        for (const peer of [b, brokenPeer]) {
          const ended = merge(retrying, frame({...next, refresh}, peer), activeReview);
          const lateRetry = merge(ended, frame(success(next, 4, "Late retry"), b));
          readSubscriptionCache(consent, lateRetry, idle, port);
          assert.deepEqual([writeAttempts, writes], [4, 3], "an old review cannot revive a failed retry");
          assert.equal(ended.sources[0]?.refresh, refresh);
          assert.equal(ended.reviewRequests?.has("a"), false);
          assert.equal(lateRetry.committedSources?.size, 0);
        }
      }
      const stale = merge(retrying, frame(interrupted, b), activeReview);
      const ignored = merge(stale, recovered);
      const stored = readSubscriptionCache(consent, ignored, idle, port);
      assert.deepEqual([writeAttempts, writes], [4, 3], "retired progress cannot displace the active retry");
      assert.equal(stored.get("a")?.revision, 3);
      assert.equal(stored.get("b")?.articles[0]?.pages[0], "Source B body");
      assert.equal(ignored.reviewRequests?.get("a")?.requestId, next.requestId);
      const delivered = merge(ignored, frame(success(next, 4, "Current retry"), b));
      assert.equal(delivered.committedSources?.size, 1);
      assert.equal(delivered.sources[0]?.articles[0]?.pages[0], "Current retry");
    }
    const started = merge(late, frame(next, b), reviewRows(next, b));
    const done = merge(started, frame(success(next, 4, "New request"), b));
    assert.equal(done.committedSources?.size, 1);
    assert.equal(done.sources[0]?.articles[0]?.pages[0], "New request");
  }
}
const denied = new Map(idle);
denied.set(a.sourceId, {sourceId: a.sourceId, url: a.url, phase: "declined"});
// The review may leave or advance before its result, even with a valid peer.
const retryAfterEnd = active(a, "retry-after-end");
const reviewing = new Map(idle);
reviewing.set(a.sourceId, {sourceId: a.sourceId, url: a.url, phase: "reviewing"});
function checkRejection(start: OnlineSubscriptionState, reviews?: typeof idle) {
  for (const refresh of ["failed", "cancelled"] as const) {
    const rejected = {...success(interrupted, 4, "Rejected"), refresh};
    const ended = mergeOnlineSubscriptions(start, frame(rejected, b), retired, reviews);
    assert.deepEqual(ended.sources[0], {...interrupted, refresh});
    const replay = merge(ended, frame(interrupted, b), activeReview);
    assert.equal(replay.reviewRequests?.has("a"), false);
    const late = merge(replay, recovered);
    assert.equal(late.committedSources?.size, 0);
    const kept = readSubscriptionCache(consent, late, idle, port);
    assert.deepEqual([writeAttempts, writes], [4, 3], "a late success cannot overwrite a rejected refresh");
    assert.equal(kept.get("a")?.revision, 3);
    const retrying = merge(late, frame(retryAfterEnd, b), reviewRows(retryAfterEnd, b));
    const done = merge(retrying, frame(success(retryAfterEnd, 4, "Current retry"), b));
    assert.equal(done.committedSources?.size, 1);
  }
}
for (const reviews of [undefined, reviewRows(b), denied, reviewRows(retryAfterEnd, b)]) {
  checkRejection(inFlight, reviews);
}
// Lagging source frames can still reject the request, never commit content.
for (const reviews of [undefined, reviewRows(b), reviewing, reviewRows(retryAfterEnd, b)]) {
  const gap = mergeOnlineSubscriptions(inFlight, frame(interrupted, b), retired, reviews);
  const lag = mergeOnlineSubscriptions(gap, frame(interrupted, b), retired, reviews);
  assert.equal(lag.reviewRequests?.has("a"), false);
  assert.equal(merge(lag, recovered).committedSources?.size, 0);
  checkRejection(lag, reviews);
}
for (const peer of [b, brokenPeer]) {
  const afterDecline = merge(inFlight, frame(a, peer), denied);
  const declinedReplay = merge(afterDecline, frame(interrupted, b), activeReview);
  readSubscriptionCache(consent, merge(declinedReplay, recovered), idle, port);
  assert.deepEqual([writeAttempts, writes], [4, 3], "a declined review cannot revive the previous request");
}

for (const foreign of [{...interrupted, requestId: "foreign"}, {...interrupted, url: b.url}]) {
  const gap = merge(inFlight, frame({...foreign, refresh: "failed"}, brokenPeer), activeReview);
  const retried = merge(gap, frame(interrupted, b), activeReview);
  assert.equal(gap.reviewRequests?.get("a")?.requestId, interrupted.requestId);
  assert.equal(merge(retried, recovered).committedSources?.size, 1, "a foreign result must not reject a live request");
}
retired.set("a", new Set(["interrupted"]));
const cancelledFrame = merge(inFlight, malformed, activeReview);
assert.equal(cancelledFrame.reviewRequests?.size, 0);
retired.delete("a");
const interruptedFrame = merge(inFlight, malformed, activeReview);
readSubscriptionCache(consent, interruptedFrame, idle, port);
assert.deepEqual([writeAttempts, writes], [4, 3]);
const completedAfterGap = merge(interruptedFrame, recovered);
const afterGap = readSubscriptionCache(consent, completedAfterGap, idle, port);
assert.deepEqual([writeAttempts, writes], [5, 4], "only the confirmed request can commit after the malformed frame");
assert.equal(afterGap.get("a")?.articles[0]?.pages[0], "Recovered A");
assert.equal(afterGap.get("b")?.articles[0]?.pages[0], "Source B body");
readSubscriptionCache(consent, merge(completedAfterGap, recovered), idle, port);
assert.deepEqual([writeAttempts, writes], [5, 4]);

// Settled IDs survive repeated idle and malformed frames only for the same registration.
const settled = merge(merge(completedAfterGap, frame(a, b)), frame(b, a));
const idleGap = merge(settled, frame(a, brokenPeer));
assert.equal(merge(idleGap, frame(interrupted, b), activeReview).reviewRequests?.has("a"), false);
const removed = merge(idleGap, frame(b), reviewRows(b));
assert.equal(merge(removed, frame(interrupted, b), activeReview).reviewRequests?.has("a"), true);
const moved = active(replacement, "interrupted");
const switched = merge(idleGap, frame(moved, b), reviewRows(moved, b));
assert.equal(switched.reviewRequests?.get("a")?.url, replacement.url);
assert.deepEqual(records.get("reader-subscription-v1:" + JSON.stringify([a.sourceId, a.url])),
  {version: 1, sourceId: a.sourceId, url: a.url, revision: 4, articles: recovered.sources[0]?.articles});

// In the legacy projection a revocation may arrive with another request's
// status. A late failure can settle the refresh, never grant access again.
const legacy = (before: OnlineSubscriptionState | undefined, source: OnlineSubscriptionSource) =>
  mergeOnlineSubscriptions(before, {available: true, sources: [source]}, retired);
const legacyRequest: OnlineSubscriptionSource = {...active(aDone, "legacy"), authorization: "authorized"};
const live = legacy(undefined, legacyRequest);
// A malformed envelope with no rows is not an intentional removal.
for (const bad of [{sources: []}, {available: "false", sources: []}]) {
  const gap = mergeOnlineSubscriptions(live, bad, retired);
  assert.equal(gap.available, false);
  assert.deepEqual(gap.sources, live.sources);
  assert.deepEqual(contents(legacy(gap, success(legacyRequest, 2, "Recovered"))), [["a", 2, ["Recovered"]]]);
  const reviewed = mergeOnlineSubscriptions(inFlight, bad, retired, activeReview);
  assert.deepEqual(reviewed.sources, inFlight.sources);
  assert.equal(reviewed.reviewRequests?.get("a")?.requestId, interrupted.requestId);
  assert.equal(merge(reviewed, recovered).sources[0]?.revision, 4);
}
assert.deepEqual(mergeOnlineSubscriptions(live, {available: true, sources: []}, retired).sources, []);
assert.deepEqual(merge(inFlight, frame()).sources, []);
const withdrawn = legacy(live, {...legacyRequest, requestId: "other", refresh: "cancelled", authorization: "unauthorized"});
assert.equal(withdrawn.sources[0]?.authorization, "unauthorized");
const legacyGap = (row: OnlineSubscriptionSource) =>
  mergeOnlineSubscriptions(live, {available: true, sources: [row, brokenPeer]}, retired);
assert.equal(legacyGap(replacement).sources[0]?.authorization, "authorized", "a foreign URL cannot revoke a grant");
const collision: OnlineSubscriptionSource = {...legacyRequest, authorization: "unauthorized", articles: invalid.articles};
const conflictingDenial = legacy(live, collision);
assert.equal(conflictingDenial.available, false);
assert.deepEqual(contents(conflictingDenial), contents(live));
for (const sources of [[collision, collision], [{...collision, url: replacement.url}]]) {
  const ambiguous = mergeOnlineSubscriptions(live, {available: true, sources}, retired);
  assert.equal(ambiguous.available, false);
  assert.deepEqual(ambiguous.sources, live.sources, "revocation requires one matching registration");
}
for (const denied of [withdrawn, legacy(live, a), legacyGap(a), conflictingDenial]) {
  assert.equal(denied.sources[0]?.authorization, "unauthorized");
  const replay = legacy(denied, legacyRequest);
  const late = legacy(replay, success(legacyRequest, 2, "Revoked bytes"));
  assert.equal(late.sources[0]?.authorization, "unauthorized");
  assert.deepEqual(contents(late), contents(live));
  const review = legacy(late, {...a, authorization: "reviewing", reviewId: "new-review"});
  const allowed = legacy(review, {...a, authorization: "authorized"});
  const next = {...legacyRequest, requestId: "next-legacy"};
  const done = legacy(legacy(allowed, next), success(next, 2, "After approval"));
  assert.equal(done.sources[0]?.articles[0]?.pages[0], "After approval");
}
for (const refresh of ["failed", "cancelled"] as const) {
  const terminal = {...success(legacyRequest, 2, "Uncommitted"), refresh};
  const ended = legacyGap(terminal);
  assert.equal(ended.available, false);
  assert.equal(ended.sources[0]?.refresh, refresh);
  assert.deepEqual(contents(ended), contents(live));
  const replayed = legacy(legacy(ended, legacyRequest), success(legacyRequest, 3, "Late bytes"));
  assert.equal(replayed.sources[0]?.refresh, refresh);
  assert.deepEqual(contents(replayed), contents(live));
  const retry = active(legacyRequest, "retry-after-gap");
  const settled = legacy(legacy(replayed, retry), success(retry, 3, "New response"));
  assert.equal(settled.sources[0]?.articles[0]?.pages[0], "New response");
  const rejected = legacy(live, {...collision, refresh});
  assert.equal(rejected.available, false);
  assert.equal(rejected.sources[0]?.authorization, "unauthorized");
  assert.equal(rejected.sources[0]?.refresh, refresh);
  assert.deepEqual(contents(rejected), contents(live));
  const unrelated = legacy(live, {...collision, requestId: "other", refresh});
  assert.equal(unrelated.sources[0]?.authorization, "unauthorized");
  assert.equal(unrelated.sources[0]?.refresh, "refreshing");
  const revoked = legacyGap({...terminal, authorization: "unauthorized"});
  assert.equal(revoked.sources[0]?.authorization, "unauthorized");
  assert.equal(revoked.sources[0]?.refresh, refresh);
  for (const foreign of [{...terminal, url: replacement.url}, {...terminal, requestId: "other"}]) {
    assert.deepEqual(legacyGap(foreign).sources, live.sources);
  }
  const late = legacy(withdrawn, terminal);
  assert.equal(late.sources[0]?.authorization, "unauthorized");
  assert.equal(late.sources[0]?.refresh, refresh);
  assert.deepEqual(contents(late), contents(live));
  assert.equal(legacy(live, terminal).sources[0]?.authorization, "authorized");
  const review = legacy(late, {...a, authorization: "reviewing", reviewId: "review-again"});
  assert.equal(legacy(review, {...a, authorization: "authorized"}).sources[0]?.authorization, "authorized");
}
// A stale review only identifies a past request. The observed retry, its
// exact registration and a newer valid revision are all required to commit.
{
  const retry = active(aDone, "bound-retry");
  const waiting = merge(completed, frame(retry, b), reviewRows(retry, b));
  const lagging = reviewRows(aRequest, b);
  const latest = success(retry, 5, "Current retry");
  const attempts = writeAttempts;
  for (const late of [aRequest, success(aRequest, 6, "Old"), success(retry, 1, "Equal"),
    success(active(a, "unrelated"), 6, "Other")]) {
    const ignored = merge(waiting, frame(late, b), lagging);
    assert.equal(ignored.reviewRequests?.get("a")?.requestId, retry.requestId);
    assert.equal(ignored.committedSources?.size, 0);
    assert.deepEqual(contents(ignored), contents(waiting));
  }
  for (const review of [denied, reviewRows(b), reviewRows(active(a, "unknown"), b),
    reviewRows(active(replacement, "request-a"), b)]) {
    assert.equal(merge(waiting, frame(latest, b), review).committedSources?.size, 0);
  }
  const damaged = merge(waiting, frame(latest, brokenPeer), lagging);
  assert.deepEqual(contents(damaged), contents(waiting));
  assert.equal(merge(damaged, frame(latest, b)).committedSources?.size, 0);
  const conflict = merge(waiting, frame({...latest, articles: invalid.articles}, b), lagging);
  assert.equal(conflict.sources[0]?.refresh, "failed");
  assert.equal(conflict.reviewRequests?.has("a"), false);
  assert.deepEqual(contents(conflict), contents(waiting));
  readSubscriptionCache(consent, merge(conflict, frame(latest, b)), idle, port);
  retired.set("a", new Set(["bound-retry"]));
  readSubscriptionCache(consent, merge(waiting, frame(latest, b), lagging), lagging, port);
  assert.equal(writeAttempts, attempts, "neither a conflict nor a cancelled retry may write");
  retired.set("a", new Set(["request-a"]));
  const afterCancel = merge(refreshing, frame(retry, b), reviewRows(retry, b));
  assert.equal(merge(afterCancel, frame(latest, b), lagging).committedSources?.size, 1,
    "a locally cancelled request can lag behind its retry without a terminal row");
  retired.delete("a");

  const done = merge(waiting, frame(latest, b), lagging);
  assert.equal(done.reviewRequests?.has("a"), false);
  assert.equal(done.committedSources?.size, 1);
  assert.equal(readSubscriptionCache(revoked, done, lagging, port).size, 0);
  assert.equal(writeAttempts, attempts);
  const saved = readSubscriptionCache(consent, done, lagging, port);
  assert.equal(saved.get("a")?.articles[0]?.pages[0], "Current retry");
  const replay = merge(done, frame(success(retry, 6, "Late"), b), lagging);
  readSubscriptionCache(consent, replay, lagging, port);
  assert.equal(writeAttempts, attempts + 1);
  assert.deepEqual(contents(replay), contents(done));
}
console.log("Reader source cache permission projection, request matching and reopen isolation passed (TS data port)");
