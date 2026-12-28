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

// The Host owns the registry, consent, and committed content. Only rows with
// an unambiguous source identity can become Reader controls.
export function readOnlineSubscriptions(
  value: unknown,
  recoverConflict?: (source: OnlineSubscriptionSource) => OnlineSubscriptionSource | undefined,
): OnlineSubscriptions {
  if (!isRecord(value) || typeof value.available !== "boolean" || !Array.isArray(value.sources)) {
    return { available: false, sources: [] };
  }
  const sources = value.sources.filter(isSource);
  const counts = new Map<string, number>();
  for (const source of sources) counts.set(source.sourceId, (counts.get(source.sourceId) ?? 0) + 1);
  const uniqueSources: OnlineSubscriptionSource[] = [];
  for (const source of sources) {
    if (counts.get(source.sourceId) !== 1) continue;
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
  const previousSources = new Map(previous?.sources.map(source => [source.sourceId, source]));
  const reviewRequests = new Map<string, ActiveReview>();
  const committedSources = new Set<OnlineSubscriptionSource>();
  function lastSettled(source: OnlineSubscriptionSource) {
    const prior = previousSources.get(source.sourceId);
    if (prior?.url !== source.url) return;
    if (currentReview(source)?.phase === "declined" && prior.requestId) return prior.requestId;
    return previousSettlement(previous, prior);
  }
  // A terminal row carries its own ID. Keep the last one while the row
  // displays idle or a new request, only for the same registered URL.
  function settlements(rows: readonly OnlineSubscriptionSource[]) {
    const result = new Map<string, string>();
    for (const source of rows) {
      if (source.refresh !== "idle" && source.refresh !== "refreshing") continue;
      const settled = lastSettled(source);
      if (settled) result.set(source.sourceId, settled);
    }
    return result;
  }
  function currentReview(source: OnlineSubscriptionSource) {
    const review = reviews?.get(source.sourceId);
    return review?.url === source.url ? review : undefined;
  }
  function pendingReview(source: OnlineSubscriptionSource, review: ResourceReviewSource | undefined) {
    const request = previous?.reviewRequests?.get(source.sourceId);
    if (request?.url !== source.url || !review || review.phase === "declined" || review.phase === "reviewing"
      || (review.phase === "refreshing" && review.requestId !== request.requestId)) return;
    return request;
  }
  function retainActiveRequest(source: OnlineSubscriptionSource) {
    const review = currentReview(source);
    const pending = pendingReview(source, review);
    if (!pending || review?.phase !== "refreshing" || retired.get(source.sourceId)?.has(pending.requestId)) return false;
    reviewRequests.set(source.sourceId, pending);
    return true;
  }
  const current = readOnlineSubscriptions(input, source => {
    const before = previousSources.get(source.sourceId);
    const pending = pendingReview(source, currentReview(source));
    if (before && pending && source.refresh === "succeeded" && source.requestId === pending.requestId
      && !retired.get(source.sourceId)?.has(pending.requestId) && advancesRevision(source, before)) {
      return { ...before, refresh: "failed" };
    }
  });
  if (previous && (!isRecord(input) || !Array.isArray(input.sources) || input.sources.length !== current.sources.length)) {
    // Keep the previous content and registration. A matching rejection must
    // settle the row too, or replayed progress can rebind the same request.
    for (const source of current.sources) {
      const ended = rejection(previousSources.get(source.sourceId), source);
      if (ended) previousSources.set(source.sourceId, ended);
    }
    const sources = [...previousSources.values()];
    for (const source of sources) {
      if (source.refresh === "refreshing") retainActiveRequest(source);
    }
    return { available: false, sources, reviewRequests, settledBeforeIdle: settlements(sources) };
  }
  const sources = current.sources.map(source => {
    const prior = previousSources.get(source.sourceId);
    const review = currentReview(source);
    if (!review && reviews?.has(source.sourceId)) {
      const pending = prior && pendingReview(prior, currentReview(prior));
      if (pending) reviewRequests.set(source.sourceId, pending);
      return prior;
    }
    const before = prior?.url === source.url ? prior : { ...source, refresh: "idle" as const, requestId: null };
    const retiredIds = retired.get(source.sourceId);
    if (review?.phase === "refreshing") {
      if (retiredIds?.has(review.requestId) || lastSettled(source) === review.requestId) {
        // A stale review can accompany the retry's own terminal result.
        // Only a replay of the older progress should leave the retry active.
        const ended = rejection(previousSources.get(source.sourceId), source);
        if (ended) return ended;
        const active = previous?.reviewRequests?.get(source.sourceId);
        if (active?.url === source.url && active.requestId !== review.requestId && !retiredIds?.has(active.requestId)) {
          reviewRequests.set(source.sourceId, active);
          return before;
        }
      } else if (source.refresh === "refreshing" && source.requestId === review.requestId) {
        reviewRequests.set(source.sourceId, review);
        return retainContent(source, before);
      }
    }
    if (source.refresh === "idle") return retainActiveRequest(source) ? before : retainContent(source, before);
    const pending = pendingReview(source, review);
    if (pending) {
      if (source.requestId === pending.requestId) {
        if (source.refresh === "failed" || source.refresh === "cancelled") return retainContent(source, before);
        if (source.refresh === "succeeded" && !retiredIds?.has(pending.requestId)
          && advancesRevision(source, before)) {
          committedSources.add(source);
          return source;
        }
      }
      // The review row drops its ID on idle; a stale result must not
      // consume the binding before the matching terminal row arrives.
      reviewRequests.set(source.sourceId, pending);
      return before;
    }
    return before.refresh === "refreshing" ? { ...before, refresh: "idle" as const, requestId: null } : before;
  }).filter(source => source !== undefined);
  return { available: current.available, sources, reviewRequests, committedSources, settledBeforeIdle: settlements(sources) };
}

// The first frame can restore committed data after reopening. Later frames
// can advance it only for an observed refresh of the same registration.
export function mergeOnlineSubscriptions(
  previous: OnlineSubscriptionState | undefined,
  input: unknown,
  retired: ReadonlyMap<string, ReadonlySet<string>>,
  reviews?: ReadonlyMap<string, ResourceReviewSource>,
): OnlineSubscriptionState {
  // The versioned projection leaves legacy availability off. Once a V1
  // request is observed, dropping that projection must not re-enable V2.
  if (previous?.reviewRequests || (reviews && isRecord(input) && input.available === false)) {
    return mergeReviewedSubscriptions(previous, input, retired, reviews);
  }
  const sources = new Map(previous?.sources.map(source => [source.sourceId, source]));
  const current = readOnlineSubscriptions(input, source => {
    if (!isRecord(input) || input.available !== true) return;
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
  if (!isRecord(input) || !Array.isArray(input.sources) || input.sources.length !== current.sources.length) {
    // A broken peer cannot grant access or supply content. A matching
    // terminal failure still settles the request, independently of revocation.
    const settledBeforeIdle = new Map(previous.settledBeforeIdle);
    for (const source of current.sources) {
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
