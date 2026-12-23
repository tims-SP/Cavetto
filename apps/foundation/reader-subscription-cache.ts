// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import { storage } from "../../packages/cavetto-sdk/src/storage.ts";
import { readOnlineSubscriptions, type OnlineSubscriptionSource, type OnlineSubscriptionState } from "./reader-online-subscriptions.ts";
import { readerResourceReviewDeclaration, type ResourceReviewSource } from "./reader-resource-review.ts";

// Declaration for Reader's separate v3 review candidate.
export const readerSubscriptionStorageDeclaration = {
  version: 3,
  permissions: ["file.picker", "storage.app"],
  resourceReview: readerResourceReviewDeclaration,
} as const;

type Snapshot = Pick<OnlineSubscriptionSource, "sourceId" | "url" | "articles"> & { revision: number };
type StoragePort = Pick<typeof storage, "get" | "set">;

function hasSubscriptionStorage(value: unknown): boolean {
  return typeof value === "object" && value !== null
    && "version" in value && value.version === readerSubscriptionStorageDeclaration.version
    && "state" in value && value.state === "granted";
}

function decodeSnapshot(value: unknown, source: OnlineSubscriptionSource): Snapshot | undefined {
  if (typeof value !== "object" || value === null || !("version" in value) || value.version !== 1
    || !("sourceId" in value) || value.sourceId !== source.sourceId || !("url" in value) || value.url !== source.url
    || !("revision" in value) || !("articles" in value)) return;
  const [decoded] = readOnlineSubscriptions({available: false, sources: [
    {...source, refresh: "idle", requestId: null, revision: value.revision, articles: value.articles},
  ]}).sources;
  if (decoded && decoded.revision !== null) {
    return { sourceId: decoded.sourceId, url: decoded.url, revision: decoded.revision, articles: decoded.articles };
  }
}

export function readSubscriptionCache(
  consent: unknown,
  state: OnlineSubscriptionState,
  reviews: ReadonlyMap<string, ResourceReviewSource> | undefined,
  privateStorage: StoragePort = storage,
): ReadonlyMap<string, Snapshot> {
  const snapshots = new Map<string, Snapshot>();
  if (!hasSubscriptionStorage(consent) || !reviews) return snapshots;

  for (const source of state.sources) {
    if (reviews.get(source.sourceId)?.url !== source.url) continue;
    const key = "reader-subscription-v1:" + JSON.stringify([source.sourceId, source.url]);
    const saved = privateStorage.get(key);
    if (!saved.ok) continue;
    const previous = decodeSnapshot(saved.value, source);
    if (previous) snapshots.set(source.sourceId, previous);
    if (!state.committedSources?.has(source) || source.revision === null
      || (saved.value !== null && !previous) || (previous && previous.revision >= source.revision)) continue;

    const {sourceId, url, revision} = source;
    const articles = source.articles.map(({id, title, pages}) => ({id, title, pages}));
    const next = {version: 1, sourceId, url, revision, articles};
    if (privateStorage.set(key, next).ok) snapshots.set(sourceId, next);
  }
  return snapshots;
}

export function withSubscriptionCache(
  consent: unknown,
  state: OnlineSubscriptionState,
  reviews: ReadonlyMap<string, ResourceReviewSource> | undefined,
  snapshots: ReadonlyMap<string, Snapshot>,
): OnlineSubscriptionState {
  if (!hasSubscriptionStorage(consent) || !reviews || !snapshots.size) return state;
  const sources = state.sources.map(source => {
    const saved = snapshots.get(source.sourceId);
    if (saved?.url !== source.url || reviews.get(source.sourceId)?.url !== source.url
      || (source.revision !== null && source.revision >= saved.revision)) return source;
    return {...source, revision: saved.revision, articles: saved.articles};
  });
  return { ...state, sources };
}
