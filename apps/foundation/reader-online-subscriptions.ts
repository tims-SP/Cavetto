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

// The Host owns the registry, consent, and committed content. Only rows with
// an unambiguous source identity can become Reader controls.
export function readOnlineSubscriptions(value: unknown): OnlineSubscriptions {
  if (!isRecord(value) || typeof value.available !== "boolean" || !Array.isArray(value.sources)) {
    return { available: false, sources: [] };
  }
  const sources = value.sources.filter(isSource);
  const counts = new Map<string, number>();
  for (const source of sources) counts.set(source.sourceId, (counts.get(source.sourceId) ?? 0) + 1);
  return { available: value.available, sources: sources.filter(source => counts.get(source.sourceId) === 1) };
}
