// Spec: docs/product/features/FTR-ECO-003-article-save.md
// Native storage is keyed by the installed owner and the exact address.
// Registration handles and request IDs are never written to the cache.
import { readOnlineSubscriptions, type OnlineSubscriptionSource, type OnlineSubscriptionState } from "./reader-online-subscriptions.ts";
import type { ResourceReviewSource } from "./reader-resource-review.ts";
import type { SubscriptionDirectory } from "./reader-subscriptions.ts";

type RecordValue = Record<string, unknown>;
function record(value: unknown): value is RecordValue {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

type Article = OnlineSubscriptionSource["articles"][number];

function pages(text: string): string[] {
  const result: string[] = [];
  let page = "", length = 0;
  // Local Reader checkpoints count Unicode scalars, not UTF-16 code units.
  for (const letter of text) {
    page += letter;
    if (++length === 320) {
      result.push(page);
      page = "";
      length = 0;
    }
  }
  if (page) result.push(page);
  return result;
}

export function prepareResource(
  input: unknown,
  current: OnlineSubscriptionState,
  retired: ReadonlyMap<string, ReadonlySet<string>>,
) {
  if (!record(input) || !record(input.document) || !Array.isArray(input.document.stories)
    || !input.document.stories.length) return null;
  const source = current.sources.find(item => item.sourceId === input.sourceId && item.url === input.url);
  if (source?.site !== "allowed" || source.refresh !== "refreshing" || !source.requestId
    || source.requestId !== input.requestId || retired.get(source.sourceId)?.has(source.requestId)
    || current.reviewRequests?.get(source.sourceId)?.requestId !== source.requestId) return null;
  const revision = (source.revision ?? 0) + 1;
  if (!Number.isSafeInteger(revision)) return null;
  const articles: Article[] = [];
  const seen = new Set<string>();
  for (const story of input.document.stories) {
    if (!record(story) || typeof story.id !== "string" || !story.id || seen.has(story.id)
      || typeof story.title !== "string" || !story.title
      || typeof story.text !== "string" || !story.text.trim()) return null;
    seen.add(story.id);
    articles.push({id:story.id, title:story.title, pages:pages(story.text)});
  }
  return {version:1, url:source.url, revision, articles};
}

function restore(source: OnlineSubscriptionSource, value: unknown) {
  if (!record(value) || value.version !== 1 || value.url !== source.url
    || typeof value.revision !== "number" || value.revision < 1) return;
  const [decoded] = readOnlineSubscriptions({available:false, sources:[
    {...source, revision:value.revision, articles:value.articles},
  ]}).sources;
  if (!decoded?.articles.length || decoded.articles.some(article =>
    !article.title || !article.pages.length || article.pages.some(page => !page))) return;
  return decoded;
}

// A preview, a loose URL and a cached snapshot cannot manufacture an
// addressable control. Only the intersection of all three live tables can.
export function registeredSubscriptions(
  directory: SubscriptionDirectory | undefined,
  reviews: ReadonlyMap<string, ResourceReviewSource> | undefined,
  records: unknown,
): OnlineSubscriptionState {
  const sources: OnlineSubscriptionSource[] = [];
  const reviewRequests = new Map<string, Extract<ResourceReviewSource, {phase:"refreshing"}>>();
  const result = {available:false, sources, reviewRequests};
  if (!reviews || directory?.version !== 1 || !Array.isArray(directory.entries)
    || !record(records) || records.version !== 1 || !Array.isArray(records.entries)) return result;
  const rows = records.entries.filter(record);
  for (const review of reviews.values()) {
    const {sourceId, url} = review;
    const entries = directory.entries.filter(entry => entry?.url === url);
    const matches = rows.filter(row => row.sourceId === sourceId);
    const row = matches[0];
    if (entries.length !== 1 || matches.length !== 1 || !row || row.url !== url
      || (row.site !== "allowed" && row.site !== "required" && row.site !== "unavailable")) continue;
    const title = entries[0]?.title;
    const empty: OnlineSubscriptionSource = {
      sourceId, url, title:typeof title === "string" && title ? title : url,
      authorization:"unauthorized", reviewId:null, refresh:"idle", requestId:null, revision:null, articles:[],
    };
    const decoded = restore(empty, row.snapshot);
    const source = decoded ?? empty;
    source.site = row.site;
    if (review.phase === "refreshing" && row.site === "allowed") {
      reviewRequests.set(sourceId, review);
      sources.push({...source, refresh:"refreshing", requestId:review.requestId});
    } else if (review.phase === "idle" && typeof row.requestId === "string" && row.requestId &&
      (row.result === "failed" || row.result === "cancelled" || (row.result === "succeeded" && decoded))) {
      sources.push({...source, refresh:row.result, requestId:row.requestId});
    } else {
      sources.push(source);
    }
  }
  return result;
}
