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
type SavedRevision = Pick<OnlineSubscriptionSource, "url" | "revision">;
type ReviewBinding = { sourceId: string; sourceVersion: string; requestId: string };
export type SubscriptionReviewIntent = ReviewBinding & { afterDecline?: true };
type ObservedReview = { requestId: string; phase: "awaiting" | "open" | "declined" };
interface SubscriptionReviewCommit {
  intent?: SubscriptionReviewIntent;
  savedRevisions?: ReadonlyMap<string, SavedRevision>;
}
type ReviewResult = ReviewBinding & (
  | { status: "failed" }
  | { status: "succeeded"; articles: readonly SubscriptionArticle[] }
);

export interface OnlineSubscriptionState extends OnlineSubscriptions {
  readonly reviewRequests?: ReadonlyMap<string, ActiveReview>;
  readonly committedSources?: ReadonlySet<OnlineSubscriptionSource>;
  readonly readerOwnsReviewResults?: boolean;
  readonly observedReview?: ObservedReview;
}

export type OnlineSubscriptionAction =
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

// Only rows with an unambiguous registration can become Reader controls.
// Older Hosts also send their committed content through this projection.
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

// Results arrive on the existing private state channel. sourceVersion is the
// exact versioned registration identifier from the trusted Host, not a path.
function readReviewResult(value: unknown): ReviewResult | undefined {
  if (!isRecord(value) || !isId(value.sourceId) || !isId(value.sourceVersion) || !isId(value.requestId)) return;
  const { sourceId, sourceVersion, requestId } = value;
  const fields = Object.keys(value).length;
  if (value.status === "failed" && fields === 4) return { sourceId, sourceVersion, requestId, status: "failed" };
  if (value.status === "succeeded" && fields === 5 && Array.isArray(value.articles) && value.articles.every(isArticle)) {
    return { sourceId, sourceVersion, requestId, status: "succeeded", articles: value.articles };
  }
}

function matchesReview(intent: ReviewBinding | undefined, source: OnlineSubscriptionSource, requestId: string) {
  return intent?.sourceId === source.sourceId && intent.sourceVersion === source.url && intent.requestId === requestId;
}

function retainContent(current: OnlineSubscriptionSource, previous: OnlineSubscriptionSource): OnlineSubscriptionSource {
  return { ...current, revision: previous.revision, articles: previous.articles };
}

function advancesRevision(source: OnlineSubscriptionSource, previous: OnlineSubscriptionSource): boolean {
  return source.revision !== null && (previous.revision === null || source.revision > previous.revision);
}

function observeReview(
  previous: ObservedReview | undefined,
  intent: SubscriptionReviewIntent | undefined,
  reviews: ReadonlyMap<string, ResourceReviewSource> | undefined,
): ObservedReview | undefined {
  if (!intent) return;
  const phase = previous?.requestId === intent.requestId ? previous.phase : intent.afterDecline ? "awaiting" : "open";
  const review = reviews?.get(intent.sourceId);
  const current = review?.url === intent.sourceVersion ? review : undefined;
  // A retry can begin while the previous decline is still projected. Wait
  // for the Host's reviewing frame; an active frame alone cannot reopen it.
  if (phase === "awaiting" && current?.phase === "reviewing") {
    return { requestId: intent.requestId, phase: "open" };
  }
  return {
    requestId: intent.requestId,
    phase: phase === "open" && current?.phase === "declined" ? "declined" : phase,
  };
}

function mergeReviewedSubscriptions(
  previous: OnlineSubscriptionState | undefined,
  input: unknown,
  retired: ReadonlyMap<string, ReadonlySet<string>>,
  reviews: ReadonlyMap<string, ResourceReviewSource> | undefined,
  commit: SubscriptionReviewCommit | undefined,
): OnlineSubscriptionState {
  // This private mode is selected once per Reader instance. An older or
  // incomplete frame cannot switch the instance back to Host revisions.
  const readerOwnsReviewResults = previous?.readerOwnsReviewResults === true
    || (!!reviews && isRecord(input) && input.available === false && input.reviewResultOwner === "reader");
  const result = readerOwnsReviewResults && isRecord(input) ? readReviewResult(input.reviewResult) : undefined;
  const observedReview = readerOwnsReviewResults ? observeReview(previous?.observedReview, commit?.intent, reviews) : undefined;
  const activeIntent = observedReview?.phase === "open" ? commit?.intent : undefined;
  const reviewState = { readerOwnsReviewResults, ...(observedReview && {observedReview}) };
  const previousSources = new Map(previous?.sources.map(source => [source.sourceId, source]));
  const reviewRequests = new Map<string, ActiveReview>();
  const committedSources = new Set<OnlineSubscriptionSource>();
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
  const current = readOnlineSubscriptions(input, source => {
    if (readerOwnsReviewResults) return;
    const before = previousSources.get(source.sourceId);
    const pending = pendingReview(source, currentReview(source));
    if (before && pending && source.refresh === "succeeded" && source.requestId === pending.requestId
      && !retired.get(source.sourceId)?.has(pending.requestId) && advancesRevision(source, before)) {
      return { ...before, refresh: "failed" };
    }
  });
  if (previous && (!isRecord(input) || !Array.isArray(input.sources) || input.sources.length !== current.sources.length)) {
    return { available: false, sources: previous.sources, reviewRequests, ...reviewState };
  }
  const sources = current.sources.map(source => {
    const prior = previousSources.get(source.sourceId);
    const review = currentReview(source);
    if (!review && reviews?.has(source.sourceId)) {
      const pending = prior && pendingReview(prior, currentReview(prior));
      if (pending) reviewRequests.set(source.sourceId, pending);
      return prior;
    }
    const initial = { ...source, refresh: "idle" as const, requestId: null };
    const before = prior?.url === source.url ? prior
      : readerOwnsReviewResults ? { ...initial, revision: null, articles: [] } : initial;
    const retiredIds = retired.get(source.sourceId);
    if (source.refresh === "refreshing" && review?.phase === "refreshing" && source.requestId === review.requestId
      && !retiredIds?.has(review.requestId) && (before.refresh === "refreshing" || before.requestId !== review.requestId)
      && (!readerOwnsReviewResults || matchesReview(activeIntent, source, review.requestId))) {
      reviewRequests.set(source.sourceId, review);
      return retainContent(source, before);
    }
    const pending = pendingReview(source, review);
    if (readerOwnsReviewResults) {
      if (!pending || retiredIds?.has(pending.requestId) || !matchesReview(activeIntent, source, pending.requestId)) {
        return before.refresh === "refreshing" ? { ...before, refresh: "idle" as const, requestId: null } : before;
      }
      if (!result || !matchesReview(result, source, pending.requestId) || review?.phase !== "idle") {
        reviewRequests.set(source.sourceId, pending);
        return before;
      }

      const articles = result.status === "succeeded" ? uniqueArticles(result.articles) : undefined;
      const saved = commit?.savedRevisions?.get(source.sourceId);
      const revision = Math.max(before.revision ?? 0, saved?.url === source.url ? saved.revision ?? 0 : 0) + 1;
      const settled = { ...before, authorization: source.authorization, reviewId: source.reviewId, requestId: pending.requestId };
      if (!articles?.length || !Number.isSafeInteger(revision)) return { ...settled, refresh: "failed" as const };
      const committed = { ...settled, articles, revision, refresh: "succeeded" as const };
      committedSources.add(committed);
      return committed;
    }
    if (source.refresh === "idle") return retainContent(source, before);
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
  return { available: current.available, sources, reviewRequests, committedSources, ...reviewState };
}

// The first frame can restore committed data after reopening. Later frames
// can advance it only for an observed refresh of the same registration.
export function mergeOnlineSubscriptions(
  previous: OnlineSubscriptionState | undefined,
  input: unknown,
  retired: ReadonlyMap<string, ReadonlySet<string>>,
  reviews?: ReadonlyMap<string, ResourceReviewSource>,
  commit?: SubscriptionReviewCommit,
): OnlineSubscriptionState {
  // The versioned projection leaves legacy availability off. Once a V1
  // request is observed, dropping that projection must not re-enable V2.
  if (previous?.reviewRequests || (reviews && isRecord(input) && input.available === false)) {
    return mergeReviewedSubscriptions(previous, input, retired, reviews, commit);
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
    return { available: false, sources: previous.sources };
  }
  return {
    available: current.available,
    sources: current.sources.map(source => {
      const previousSource = sources.get(source.sourceId);
      if (!previousSource || previousSource.url !== source.url) return source;
      if (source.refresh === "idle") return retainContent(source, previousSource);
      // Revocation belongs to the registration, even when its frame carries
      // an unrelated refresh result. Keep the last accepted refresh state.
      const before = source.authorization === "unauthorized" && previousSource.authorization !== "unauthorized"
        ? { ...previousSource, authorization: source.authorization, reviewId: null }
        : previousSource;
      const sameRequest = source.requestId === before.requestId;
      const retiredRequest = source.requestId !== null && retired.get(source.sourceId)?.has(source.requestId);
      if (source.refresh === "refreshing") {
        return source.authorization !== "authorized" || retiredRequest
          || (sameRequest && before.refresh !== "refreshing") ? before : retainContent(source, before);
      }
      if (!sameRequest || (before.refresh !== "refreshing" && before.refresh !== source.refresh)) return before;
      if (source.refresh !== "succeeded") return retainContent(source, before);
      if (!current.available || retiredRequest || source.authorization !== "authorized"
        || before.authorization !== "authorized" || source.revision === null
        || (before.revision !== null && source.revision < before.revision)) return before;
      if (before.refresh === "refreshing") return advancesRevision(source, before) ? source : before;
      return retainContent(source, before);
    }),
  };
}
