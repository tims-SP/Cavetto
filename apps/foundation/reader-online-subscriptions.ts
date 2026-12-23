// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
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
    } else if (value.available) {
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

// The first frame can restore committed data after reopening. Later frames
// can advance it only for an observed refresh of the same registration.
export function mergeOnlineSubscriptions(
  previous: OnlineSubscriptions | undefined,
  input: unknown,
  retired: ReadonlyMap<string, ReadonlySet<string>>,
): OnlineSubscriptions {
  const sources = new Map(previous?.sources.map(source => [source.sourceId, source]));
  const current = readOnlineSubscriptions(input, source => {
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
