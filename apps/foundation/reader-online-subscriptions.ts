// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import type { ResourceReviewSource } from "./reader-resource-review.ts";

const authorizations = ["unauthorized", "reviewing", "authorized"] as const;
const refreshes = ["idle", "refreshing", "succeeded", "failed", "cancelled"] as const;

export type SubscriptionAuthorization = typeof authorizations[number];
export type SubscriptionRefresh = typeof refreshes[number];

interface SubscriptionArticle {
  id: string;
  title: string;
  pages: readonly string[];
}

export interface OnlineSubscriptionSource {
  sourceId: string;
  /** Presence identifies a registered native resource with a separate site decision. */
  site?: "required" | "allowed" | "unavailable";
  title: string;
  url: string;
  authorization: SubscriptionAuthorization;
  reviewId: string | null;
  refresh: SubscriptionRefresh;
  requestId: string | null;
  /** Monotonic committed content revision. Null means no saved snapshot. */
  revision: number | null;
  articles: readonly SubscriptionArticle[];
}

export interface OnlineSubscriptions {
  available: boolean;
  sources: readonly OnlineSubscriptionSource[];
}

type ActiveReview = Extract<ResourceReviewSource, { phase: "refreshing" }>;

export interface OnlineSubscriptionState extends OnlineSubscriptions {
  readonly reviewRequests?: ReadonlyMap<string, ActiveReview>;
  /** Superseded rows still present in the current review projection cannot offer actions. */
  readonly staleReviews?: ReadonlyMap<string, ActiveReview>;
  /** One settled request per registration through idle and the next refresh. Never persisted. */
  readonly settledBeforeIdle?: ReadonlyMap<string, string>;
  readonly committedSources?: ReadonlySet<OnlineSubscriptionSource>;
}

export type OnlineSubscriptionAction =
  | { action: "review_subscription_site"; sourceId: string; allow: boolean }
  | { action: "review_subscription" | "refresh_subscription" | "revoke_subscription"; sourceId: string }
  | { action: "confirm_subscription"; sourceId: string; reviewId: string }
  | { action: "cancel_subscription_refresh"; sourceId: string; requestId: string };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function isId(value: unknown): value is string {
  return typeof value === "string" && value.length > 0;
}

function isArticle(value: unknown): value is SubscriptionArticle {
  return isRecord(value) && isId(value.id) && typeof value.title === "string"
    && Array.isArray(value.pages) && value.pages.every(page => typeof page === "string");
}

function isSource(value: unknown): value is OnlineSubscriptionSource {
  if (!isRecord(value) || !isId(value.sourceId) || !isId(value.title) || !isId(value.url)
    || !authorizations.some(state => state === value.authorization)
    || !refreshes.some(state => state === value.refresh)) return false;
  if (value.authorization === "reviewing" ? !isId(value.reviewId) : value.reviewId !== null) return false;
  if (value.refresh === "idle" ? value.requestId !== null : !isId(value.requestId)) return false;
  const revision = value.revision;
  if (value.refresh === "succeeded" && revision === null) return false;
  return Array.isArray(value.articles) && value.articles.every(isArticle)
    && (revision === null ? value.articles.length === 0
      : typeof revision === "number" && Number.isSafeInteger(revision) && revision >= 0);
}

// Exact copies can share an ID within a source. Conflicting copies make the
// snapshot ambiguous, so the caller retains the previous committed content.
function uniqueArticles(articles: readonly SubscriptionArticle[]): readonly SubscriptionArticle[] | undefined {
  const byId = new Map<string, SubscriptionArticle>();
  for (const article of articles) {
    const first = byId.get(article.id);
    if (!first) {
      byId.set(article.id, article);
    } else if (article.title !== first.title || article.pages.length !== first.pages.length
      || article.pages.some((page, index) => page !== first.pages[index])) {
      return undefined;
    }
  }
  return byId.size === articles.length ? articles : [...byId.values()];
}

function isFrame(value: unknown): value is { available: boolean; sources: unknown[] } {
  return isRecord(value) && typeof value.available === "boolean" && Array.isArray(value.sources);
}

// Only unambiguous source rows can become Reader controls.
export function readOnlineSubscriptions(
  value: unknown,
  recoverConflict?: (source: OnlineSubscriptionSource) => OnlineSubscriptionSource | undefined,
): OnlineSubscriptions {
  if (!isFrame(value)) {
    return { available: false, sources: [] };
  }
  const sources = value.sources.filter(isSource);
  const counts = new Map<string, number>();
  for (const source of sources) counts.set(source.sourceId, (counts.get(source.sourceId) ?? 0) + 1);
  const uniqueSources: OnlineSubscriptionSource[] = [];
  for (let source of sources) {
    if (counts.get(source.sourceId) !== 1) continue;
    // Only a native registration can supply the site decision.
    if (source.site !== undefined) {
      source = { ...source };
      delete source.site;
    }
    const articles = uniqueArticles(source.articles);
    if (articles) {
      uniqueSources.push(articles === source.articles ? source : { ...source, articles });
    } else {
      const recovered = recoverConflict?.(source);
      if (recovered) uniqueSources.push(recovered);
    }
  }
  return { available: value.available, sources: uniqueSources };
}

function retainContent(current: OnlineSubscriptionSource, previous: OnlineSubscriptionSource): OnlineSubscriptionSource {
  return { ...current, revision: previous.revision, articles: previous.articles };
}

function advancesRevision(source: OnlineSubscriptionSource, previous: OnlineSubscriptionSource): boolean {
  return source.revision !== null && (previous.revision === null || source.revision > previous.revision);
}

function previousSettlement(state: OnlineSubscriptionState | undefined, prior: OnlineSubscriptionSource) {
  if (prior.refresh !== "refreshing" && prior.requestId) return prior.requestId;
  return state?.settledBeforeIdle?.get(prior.sourceId);
}

function rejection(before: OnlineSubscriptionSource | undefined, source: OnlineSubscriptionSource): OnlineSubscriptionSource | undefined {
  if ((source.refresh === "failed" || source.refresh === "cancelled")
    && before?.url === source.url && before.refresh === "refreshing" && before.requestId === source.requestId) {
    return { ...before, refresh: source.refresh };
  }
}

function mergeReviewedSubscriptions(
  previous: OnlineSubscriptionState | undefined,
  input: unknown,
  retired: ReadonlyMap<string, ReadonlySet<string>>,
  reviews: ReadonlyMap<string, ResourceReviewSource> | undefined,
): OnlineSubscriptionState {
  const prior = new Map(previous?.sources.map(row => [row.sourceId, row]));
  const reviewRequests = new Map<string, ActiveReview>();
  const staleReviews = new Map<string, ActiveReview>();
  const committedSources = new Set<OnlineSubscriptionSource>();
  const settledBeforeIdle = new Map<string, string>();

  // A lagging review stays stale until replaced.
  for (const [id, review] of reviews ?? []) {
    if (review.phase !== "refreshing") continue;
    const before = prior.get(id);
    const stale = previous?.staleReviews?.get(id);
    const repeated = stale?.url === review.url && stale.requestId === review.requestId;
    if (retired.get(id)?.has(review.requestId) || (before?.url === review.url &&
        (previousSettlement(previous, before) === review.requestId || repeated))) {
      staleReviews.set(id, review);
    }
  }
  // Only a valid result frame may use an earlier, proven retry binding.
  function binding(source: OnlineSubscriptionSource, allowStale = false) {
    const { sourceId, url } = source;
    const request = previous?.reviewRequests?.get(sourceId);
    const review = reviews?.get(sourceId);
    if (request?.url !== url || review?.url !== url) return;
    if (review.phase === "idle") return request;
    if (review.phase !== "refreshing") return;
    if (review.requestId === request.requestId) return request;
    if (allowStale && staleReviews.has(sourceId) && !retired.get(sourceId)?.has(request.requestId)) return request;
  }
  function matchesSuccess(source: OnlineSubscriptionSource) {
    if (source.refresh !== "succeeded" || !source.requestId || retired.get(source.sourceId)?.has(source.requestId)) return false;
    const before = prior.get(source.sourceId);
    return before?.refresh === "refreshing" && before.url === source.url && before.requestId === source.requestId
      && binding(source, true)?.requestId === source.requestId && advancesRevision(source, before);
  }
  const conflicts: OnlineSubscriptionSource[] = [];
  const current = readOnlineSubscriptions(input, source => {
    conflicts.push(source);
    const before = prior.get(source.sourceId);
    if (before && matchesSuccess(source)) return { ...before, refresh: "failed" };
  });
  const malformed = previous && (!isFrame(input) || input.sources.length !== current.sources.length);
  if (malformed) {
    // A broken frame can settle a rejection but cannot authorize a refresh.
    for (const source of current.sources.concat(conflicts)) {
      const ended = rejection(prior.get(source.sourceId), source);
      if (ended) prior.set(source.sourceId, ended);
    }
    for (const source of prior.values()) {
      if (source.refresh !== "refreshing" || reviews?.get(source.sourceId)?.phase !== "refreshing") continue;
      const request = binding(source);
      if (request && !retired.get(source.sourceId)?.has(request.requestId)) {
        reviewRequests.set(source.sourceId, request);
      }
    }
  }
  const sources = malformed ? [...prior.values()] : current.sources.map(source => {
    const { sourceId, url, refresh, requestId } = source;
    const old = prior.get(sourceId);
    const review = reviews?.get(sourceId);
    if (review && review.url !== url) {
      const request = old && binding(old);
      if (request) reviewRequests.set(sourceId, request);
      return old;
    }
    const before = old?.url === url ? old : { ...source, refresh: "idle" as const, requestId: null };
    if (matchesSuccess(source)) {
      committedSources.add(source);
      return source;
    }
    const stale = staleReviews.has(sourceId);
    if (!stale && review?.phase === "refreshing" && refresh === "refreshing" && requestId === review.requestId) {
      reviewRequests.set(sourceId, review);
      return retainContent(source, before);
    }
    const pending = binding(source, true);
    // A rejection can arrive after its review.
    if (stale || !pending) {
      const ended = rejection(old, source);
      if (ended) return ended;
    }
    if (refresh === "idle" && (!pending || review?.phase !== "refreshing"
      || retired.get(sourceId)?.has(pending.requestId))) {
      return retainContent(source, before);
    }
    if (pending) {
      if (requestId === pending.requestId && (refresh === "failed" || refresh === "cancelled")) {
        return retainContent(source, before);
      }
      // An unmatched result cannot consume the retry's original binding.
      reviewRequests.set(sourceId, pending);
      return before;
    }
    // Keep the ID for a late rejection, without retaining permission to commit.
    if (refresh === "refreshing" && requestId === before.requestId && review?.phase !== "declined") return before;
    return before.refresh === "refreshing" ? { ...before, refresh: "idle" as const, requestId: null } : before;
  }).filter(source => source !== undefined);

  // A terminal row carries its own ID through the next idle or retry.
  for (const { sourceId, url, refresh } of sources) {
    const old = prior.get(sourceId);
    if (old?.url !== url || (refresh !== "idle" && refresh !== "refreshing")) continue;
    const review = reviews?.get(sourceId);
    const settled = review?.url === url && review.phase === "declined" && old.requestId
      ? old.requestId : previousSettlement(previous, old);
    if (settled) settledBeforeIdle.set(sourceId, settled);
  }
  const state = { sources, reviewRequests, staleReviews, settledBeforeIdle };
  return malformed ? { ...state, available: false } : { ...state, available: current.available, committedSources };
}

// After restore, only an observed refresh can advance a registration.
export function mergeOnlineSubscriptions(
  previous: OnlineSubscriptionState | undefined,
  input: unknown,
  retired: ReadonlyMap<string, ReadonlySet<string>>,
  reviews?: ReadonlyMap<string, ResourceReviewSource>,
): OnlineSubscriptionState {
  // Dropping a V1 review cannot re-enable the legacy projection.
  if (previous?.reviewRequests || (reviews && isRecord(input) && input.available === false)) {
    return mergeReviewedSubscriptions(previous, input, retired, reviews);
  }
  const sources = new Map(previous?.sources.map(source => [source.sourceId, source]));
  const conflicts: OnlineSubscriptionSource[] = [];
  const current = readOnlineSubscriptions(input, source => {
    conflicts.push(source);
    if (!isFrame(input) || !input.available) return;
    const before = sources.get(source.sourceId);
    if (!before || before.url !== source.url || before.refresh !== "refreshing" || source.refresh !== "succeeded"
      || before.authorization !== "authorized" || source.authorization !== "authorized"
      || source.requestId === null || before.requestId !== source.requestId
      || retired.get(source.sourceId)?.has(source.requestId) || !advancesRevision(source, before)) return;
    // The conflicting content cannot replace the last good snapshot. Only
    // the current request for this registration can settle as a failure.
    return { ...before, refresh: "failed" };
  });
  if (!previous) return current;
  if (!isFrame(input) || input.sources.length !== current.sources.length) {
    // Even a row with conflicting articles can revoke access or reject
    // its own request. No content or grant may cross a broken frame.
    const settledBeforeIdle = new Map(previous.settledBeforeIdle);
    for (const source of current.sources.concat(conflicts)) {
      const before = sources.get(source.sourceId);
      if (before?.url !== source.url) continue;
      const ended = rejection(before, source);
      if (source.authorization === "unauthorized") {
        sources.set(source.sourceId, { ...(ended ?? before), authorization: "unauthorized", reviewId: null });
        if (before.requestId) settledBeforeIdle.set(source.sourceId, before.requestId);
      } else if (ended) sources.set(source.sourceId, ended);
    }
    return { available: false, sources: [...sources.values()], settledBeforeIdle };
  }
  const settledBeforeIdle = new Map<string, string>();
  return {
    available: current.available,
    settledBeforeIdle,
    sources: current.sources.map(source => {
      const previousSource = sources.get(source.sourceId);
      if (!previousSource || previousSource.url !== source.url) return source;
      const settled = source.authorization === "unauthorized" && previousSource.requestId
        ? previousSource.requestId : previousSettlement(previous, previousSource);
      if (settled) settledBeforeIdle.set(source.sourceId, settled);
      if (source.refresh === "idle") return retainContent(source, previousSource);
      // Revocation belongs to the registration, even when its frame carries
      // an unrelated refresh result. Keep the last accepted refresh state.
      const before = source.authorization === "unauthorized" && previousSource.authorization !== "unauthorized"
        ? { ...previousSource, authorization: source.authorization, reviewId: null }
        : previousSource;
      const sameRequest = source.requestId === before.requestId;
      const retiredRequest = source.requestId !== null && retired.get(source.sourceId)?.has(source.requestId);
      if (source.refresh === "refreshing") {
        return source.authorization !== "authorized" || retiredRequest || source.requestId === settled
          || (sameRequest && before.authorization !== "authorized") ? before : retainContent(source, before);
      }
      if (!sameRequest || (before.refresh !== "refreshing" && before.refresh !== source.refresh)) return before;
      if (source.refresh !== "succeeded") {
        // An earlier grant echoed by a failure cannot undo a newer revocation.
        if (source.authorization === "authorized" && before.authorization !== "authorized") {
          return { ...before, refresh: source.refresh };
        }
        return retainContent(source, before);
      }
      if (!current.available || retiredRequest || source.authorization !== "authorized"
        || before.authorization !== "authorized" || source.revision === null
        || (before.revision !== null && source.revision < before.revision)) return before;
      if (before.refresh === "refreshing") return advancesRevision(source, before) ? source : before;
      return retainContent(source, before);
    }),
  };
}
