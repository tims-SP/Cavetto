// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import { start, Heading, Action, searchKey, theme } from "./app.tsx";
import { compactListTitle, FilterSummary, ReadingJump, ReadingSize, WorkList } from "./work-list.tsx";
import { mediaTitles } from "./media-titles.ts";
import { createRemoval } from "./media-selection.ts";
import { RemoveItem } from "./media-workspace.tsx";
import { foldSearchWidth } from "./search-key.ts";
import { Button, Input } from "../../packages/ui-kit/solid/index.js";
import { Animated } from "../../packages/ui-kit/solid/motion.jsx";
import { For, Show, createEffect, createMemo, createSignal, flush } from "solid-js";

import { planSubscriptions, SUBSCRIPTION_LIMIT, type Subscription, type SubscriptionDirectory, type SubscriptionPreview } from "./reader-subscriptions.ts";
import {
  mergeOnlineSubscriptions, type OnlineSubscriptionAction, type OnlineSubscriptionSource,
  type OnlineSubscriptionState, type OnlineSubscriptions, type SubscriptionRefresh,
} from "./reader-online-subscriptions.ts";
import { readResourceReview, readerResourceReviewDeclaration, type ResourceReviewSource } from "./reader-resource-review.ts";
import { readSubscriptionCache, withSubscriptionCache } from "./reader-subscription-cache.ts";
import { prepareResource, registeredSubscriptions } from "./reader-registered-resources.ts";

interface OpmlState {
  available: boolean;
  unavailable?: boolean;
  catalog: SubscriptionDirectory;
  removalToken?: string;
  preview?: SubscriptionPreview | null;
  status?: string;
}

// The saved directory is independent of the import preview and online article cache.
function SavedDirectory(props: {
  entries: readonly Subscription[];
  removalToken: string | undefined;
  request: (action: string, data?: Record<string, unknown>) => void;
}) {
  const [open, setOpen] = createSignal(false);
  const [picked, pick] = createSignal<string>();
  const key = (entry: Subscription) => JSON.stringify([entry.url, entry.title, entry.folder]);
  const selected = createMemo(() => {
    const choice = picked();
    if (open() && choice) return props.entries.find(entry => key(entry) === choice);
  });
  const removable = createMemo(() => {
    const entry = selected(), token = props.removalToken;
    if (!entry || typeof token !== "string" || !token) return;
    const index = props.entries.indexOf(entry);
    if (index < 0) return;
    return { id: key(entry), name: entry.title, token, index };
  });
  const removal = createRemoval(removable, id => {
    const target = removable();
    if (target?.id === id) props.request("remove_opml", { token: target.token, index: target.index });
  }, () => removable()?.token, () => removable()?.index.toString());
  return (
    <column gap={6} minWidth={0} width="full">
      <Button id="reader-directory" label="Browse directory" name="Browse saved OPML directory" expanded={open()} theme={theme().name}
        size="sm" variant="outline" onClick={() => setOpen(value => !value)} />
      <Show when={open()}>
        <WorkList id="reader-directory" items={props.entries} selected={selected()} itemKey={key}
          title={entry => entry.title} keywords={entry => [entry.folder, entry.url]}
          rowLabel={entry => compactListTitle((props.entries.indexOf(entry) + 1) + " · " + entry.title)}
          placeholder="Find a name, folder or URL" onPick={entry => pick(key(entry))} />
        <Show when={selected() && picked()} keyed>{_key => (
          <column gap={4} minWidth={0} width="full">
            <label id="reader-directory-title" selectable width="full" color={theme().ink}>{selected()?.title}</label>
            <Show when={selected()?.folder}>
              <label id="reader-directory-folder" selectable width="full" color={theme().muted}>{selected()?.folder}</label>
            </Show>
            <label id="reader-directory-url" selectable width="full" color={theme().ink}>{selected()?.url}</label>
            <Show when={removable()}>{target => (
              <RemoveItem id="reader-directory" confirmId={"reader-directory-remove-confirm-" + target().index}
                removal={removal} label="Remove subscription"
                warning={"Remove “" + target().name + "” from the saved directory? Your articles and exports will stay in place."} />
            )}</Show>
          </column>
        )}</Show>
      </Show>
    </column>
  );
}

function SubscriptionPanel(props: {
  value: OpmlState | undefined;
  pending: boolean;
  request: (action: string, data?: Record<string, unknown>) => void;
}) {
  const [name, setName] = createSignal("Subscriptions.opml");
  const plan = createMemo(() => {
    const value = props.value;
    return value?.preview ? planSubscriptions(value.catalog, value.preview) : undefined;
  });
  // Cancel carries no token to the host. A replacement preview must retire its predecessor's controls.
  function available(token?: string) {
    flush();
    return !props.pending && props.value?.available && (token === undefined || props.value.preview?.token === token);
  }
  return (
    <column id="reader-subscriptions" gap={8} width="full">
      <row align="center" gap={12} flexWrap={true}>
        <Heading level={3}>Subscriptions · OPML</Heading>
        <Show when={props.value?.available} fallback={<label color={theme().muted}>OPML is unavailable in this Host build.</label>}>
          <label id="reader-subscription-count" color={theme().ink}>{(props.value?.unavailable ? "Directory unavailable · last known " : "Saved directory · ") + (props.value?.catalog.entries.length ?? 0) + " subscriptions"}</label>
          <Action id="reader-open-opml" compact disabled={props.pending} onClick={() => {
            if (available()) props.request("open_opml");
          }}>Preview OPML file</Action>
        </Show>
      </row>
      <Show when={props.value?.available}>
        <label color={theme().muted}>Import previews a local directory. No feed is fetched and your current article stays open.</label>
        <Show when={!props.value?.unavailable && (props.value?.catalog.entries.length ?? 0) >= SUBSCRIPTION_LIMIT}>
          <label id="reader-directory-full" width="full" color={theme().muted}>
            {props.value?.preview ? "Directory full. Cancel import to manage saved subscriptions."
              : props.value?.removalToken ? "Directory full. Open Browse directory and remove a subscription to make room."
              : "Directory full."}
          </label>
        </Show>
        <Show when={props.value?.preview?.token} keyed>{token => (
          <column gap={6}>
            <label id="reader-opml-preview" role="status" color={theme().ink}>{plan()?.added.length} new · {plan()?.skipped} skipped</label>
            <For each={plan()?.added}>{entry => <label width="full" color={theme().ink}>{entry.title + " · " + entry.url + (entry.folder ? " · " + entry.folder : "")}</label>}</For>
            <row gap={8}>
              <Action id="reader-cancel-opml" compact disabled={props.pending} onClick={() => {
                if (available(token)) props.request("cancel_opml");
              }}>Cancel import</Action>
              <Action id="reader-confirm-opml" primary compact disabled={props.pending || !plan()?.added.length || !!props.value?.unavailable}
                onClick={() => {
                  if (!available(token) || props.value?.unavailable) return;
                  const selected = plan();
                  if (selected?.added.length) props.request("confirm_opml", {token, catalog: selected.catalog});
                }}>Import subscriptions</Action>
            </row>
          </column>
        )}</Show>
        <Show when={!!props.value?.catalog.entries.length}>
          <Show when={!props.value?.unavailable}>
            <SavedDirectory entries={props.value?.catalog.entries ?? []} request={props.request}
              removalToken={props.value?.available && !props.value.unavailable && !props.value.preview && !props.pending
                ? props.value.removalToken : undefined} />
          </Show>
          <row align="center" gap={8} flexWrap={true}>
            <Input id="reader-opml-name" name="OPML export filename" value={name()} onInput={setName} theme={theme().name} />
            <Action id="reader-export-opml" compact disabled={props.pending || !!props.value?.unavailable}
              onClick={() => {
                if (available() && !props.value?.unavailable && props.value?.catalog.entries.length) {
                  props.request("export_opml", {name: name()});
                }
              }}>Export OPML to Files</Action>
          </row>
        </Show>
      </Show>
      <Show when={props.value?.status}><label id="reader-opml-status" role="status" color={theme().ink}>{props.value?.status}</label></Show>
    </column>
  );
}

const subscriptionRefreshLabels: Record<SubscriptionRefresh, string> = {
  idle: "No refresh in progress", refreshing: "Refreshing…", succeeded: "Refresh complete",
  failed: "Refresh failed", cancelled: "Refresh cancelled",
};

interface OnlineReading {
  sourceKey?: string;
  positions: ReadonlyMap<string, { articleId: string; pages: ReadonlyMap<string, number> }>;
}

function subscriptionKey(source: OnlineSubscriptionSource): string {
  return JSON.stringify([source.sourceId, source.url]);
}

type SavedStory = { source: OnlineSubscriptionSource; article: OnlineSubscriptionSource["articles"][number] };

// Each feed keeps its published order. A large source cannot push every
// other source behind it, and matching titles or IDs remain distinct.
function allSaved(sources: readonly OnlineSubscriptionSource[]) {
  const rows: SavedStory[] = [];
  let remaining = sources.filter(source => source.articles.length);
  for (let index = 0; remaining.length; index++) {
    for (const source of remaining) rows.push({source, article:source.articles[index]!});
    remaining = remaining.filter(source => source.articles.length > index + 1);
  }
  return rows;
}

function OnlineSubscriptionPanel(props: {
  value: OnlineSubscriptionState;
  resourceReview: ReadonlyMap<string, ResourceReviewSource> | undefined;
  pending: boolean;
  reading: OnlineReading;
  transferBusy: boolean;
  setReading: (update: (previous: OnlineReading) => OnlineReading) => void;
  retireRequest: (sourceId: string, requestId: string) => void;
  isRequestRetired: (sourceId: string, requestId: string) => boolean;
  request: (action: string, data?: Record<string, unknown>) => void;
}) {
  function hasActiveRefresh(source: OnlineSubscriptionSource) {
    const {sourceId, requestId} = source;
    if (source.refresh !== "refreshing" || requestId === null || props.isRequestRetired(sourceId, requestId)) return false;
    // Versioned review frames lose their request ID on idle. Only the
    // retained binding can block another review while its result arrives.
    const requests = props.value.reviewRequests;
    if (!requests) return source.authorization === "authorized";
    const active = requests.get(sourceId);
    return active?.requestId === requestId && active.url === source.url;
  }
  function canReview(source: OnlineSubscriptionSource, review: ResourceReviewSource) {
    return review.phase === "declined" || (review.phase === "idle" && !hasActiveRefresh(source));
  }
  function actionableReview(source: OnlineSubscriptionSource) {
    const review = props.resourceReview?.get(source.sourceId);
    if (review?.url !== source.url || props.value.staleReviews?.get(source.sourceId) === review) return;
    // The result may settle before its own review row leaves "refreshing".
    if (review.phase === "refreshing" && review.requestId === source.requestId && source.refresh !== "refreshing") return;
    return review;
  }
  function send(source: OnlineSubscriptionSource, review: ResourceReviewSource, action: OnlineSubscriptionAction) {
    flush();
    if (props.pending || !props.value.sources.includes(source) || actionableReview(source) !== review) return;
    if (props.transferBusy && action.action !== "cancel_subscription_refresh") return;
    if (action.action === "review_subscription" &&
      (!canReview(source, review) || (source.site !== undefined && source.site !== "allowed"))) return;
    if (action.action === "review_subscription_site" &&
      (!canReview(source, review) || source.site !== (action.allow ? "required" : "allowed"))) return;
    if (review.phase === "refreshing") props.retireRequest(source.sourceId, review.requestId);
    const { action: name, ...data } = action;
    props.request(name, data);
  }
  const saved = createMemo(() => {
    const {sourceKey, positions} = props.reading;
    if (sourceKey === undefined) return;
    const source = props.value.sources.find(row => subscriptionKey(row) === sourceKey);
    if (!source) return;
    const position = positions.get(sourceKey);
    const index = Math.max(0, source.articles.findIndex(article => article.id === position?.articleId));
    const article = source.articles[index];
    if (!article) return;
    const page = Math.min(position?.pages.get(article.id) ?? 0, Math.max(0, article.pages.length - 1));
    const binding = JSON.stringify([sourceKey, source.revision]);
    return { source, sourceKey, article, index, page, binding };
  });
  const stories = createMemo(() => allSaved(props.value.sources));
  const storyKey = ({ source, article }: SavedStory) => JSON.stringify([source.sourceId, source.url, article.id]);
  const storyTitle = ({ source, article }: SavedStory) => source.title + " · " + article.title;
  const storyTitles = createMemo(() => mediaTitles(stories().map(row => ({
    id: storyKey(row), name: storyTitle(row),
  }))));
  const directory = createMemo(() => stories().length ? JSON.stringify(props.value.sources.map(
    source => [source.sourceId, source.url, source.revision],
  )) : undefined);
  const selection = createMemo(() => stories().find(row => row.article === saved()?.article && row.source === saved()?.source));
  function read(source: OnlineSubscriptionSource, selected?: SavedStory["article"]) {
    flush();
    const first = selected ?? source.articles[0];
    if (!props.value.sources.includes(source) || !first || !source.articles.includes(first)) return;
    const sourceKey = subscriptionKey(source);
    props.setReading(previous => {
      const prior = previous.positions.get(sourceKey);
      if (!selected && prior && source.articles.some(article => article.id === prior.articleId)) {
        return { ...previous, sourceKey };
      }
      // Opening the first article is a selection, even without a page turn.
      const positions = new Map(previous.positions);
      positions.set(sourceKey, { articleId:first.id, pages:prior?.pages ?? new Map() });
      return { positions, sourceKey };
    });
  }
  // Selecting an article resumes its page. Only an explicit page turn or
  // passage jump replaces the saved position within that article.
  function move(
    binding: string,
    locate: (current: NonNullable<ReturnType<typeof saved>>) => [index: number, page?: number] | undefined,
  ) {
    flush();
    const current = saved();
    if (!current || current.binding !== binding) return;
    const target = locate(current);
    if (!target) return;
    const [index, page] = target;
    const article = current.source.articles[index];
    if (!article) return;
    if (page !== undefined && (page < 0 || page >= (article.pages.length || 1))) return;
    props.setReading(previous => {
      const positions = new Map(previous.positions);
      const pages = new Map(positions.get(current.sourceKey)?.pages);
      if (page !== undefined) pages.set(article.id, page);
      positions.set(current.sourceKey, { articleId: article.id, pages });
      return { sourceKey: current.sourceKey, positions };
    });
  }
  return (
    <column id="reader-online-subscriptions" gap={8} width="full">
      <Heading level={3}>Online subscriptions</Heading>
      <Show when={directory()} keyed>{binding => (
        <column width="full" gap={6}>
          <Heading level={3}>All saved articles</Heading>
          <WorkList id="reader-all-saved" items={stories()} selected={selection()} itemKey={storyKey}
            title={storyTitle} rowLabel={row => storyTitles().get(storyKey(row))?.row ?? compactListTitle(storyTitle(row))}
            keywords={row => [row.source.url]} placeholder="Search saved titles or sources"
            onPick={row => {
              flush();
              if (binding === directory()) read(row.source, row.article);
            }} />
        </column>
      )}</Show>
      <Show when={saved()?.binding} keyed>{binding => {
        const [searching, setSearching] = createSignal(false);
        return <Show when={saved()}>{current => (
          <column id="reader-online-reading" gap={8} width="full" minWidth={0}>
            <row gap={8} flexWrap={true}>
              <Heading level={3}>{current().source.title}</Heading>
              <Action id="reader-online-close-reading" compact
                onClick={() => {
                  flush();
                  if (saved()?.binding === binding) props.setReading(previous => ({ positions: previous.positions }));
                }}>Close saved articles</Action>
            </row>
            <label id="reader-online-article-title" width="full" fontWeight="bold">{current().article.title}</label>
            <label id="reader-online-reading-position" color={theme().muted} fontSize={13}>
              {"Article " + (current().index + 1) + " of " + current().source.articles.length +
                " · Page " + (current().page + 1) + " of " + Math.max(1, current().article.pages.length)}
            </label>
            <PassageSearch prefix="reader-online-" name="Search saved article text" articles={current().source.articles}
              index={current().index} page={current().page} select={(index, page) => move(binding, () => [index, page])}
              open={searching()} onOpenChange={setSearching} disabled={false} />
            <Show when={JSON.stringify([current().article.id, current().page])} keyed>{_body => (
              <label id="reader-online-article-body" width="full" selectable>{current().article.pages[current().page] ?? ""}</label>
            )}</Show>
            <row gap={8} flexWrap={true}>
              <Action id="reader-online-previous-article" compact disabled={current().index === 0}
                onClick={() => move(binding, ({index}) => [index - 1])}>Previous article</Action>
              <Action id="reader-online-next-article" compact disabled={current().index + 1 >= current().source.articles.length}
                onClick={() => move(binding, ({index}) => [index + 1])}>Next article</Action>
              <Action id="reader-online-previous-page" compact disabled={current().page === 0}
                onClick={() => move(binding, ({index, page}) => [index, page - 1])}>Back a page</Action>
              <Action id="reader-online-next-page" compact disabled={current().page + 1 >= current().article.pages.length}
                onClick={() => move(binding, ({index, page}) => [index, page + 1])}>Next page</Action>
              <Show when={current().article.pages.length > 1 && current().article.id} keyed>{id => (
                <ReadingJump id="reader-online-jump" unit="Page" count={current().article.pages.length}
                  position={current().page} onJump={page =>
                    move(binding, entry => entry.article.id === id ? [entry.index, page] : undefined)} />
              )}</Show>
            </row>
          </column>
        )}</Show>;
      }}</Show>
      <Show when={!props.resourceReview}>
        <label id="reader-online-unavailable" role="status" color={theme().muted}>
          Online subscriptions are unavailable in this Host build.
        </label>
      </Show>
      <For each={props.value.sources}>{source => {
        const sourceId = source.sourceId;
        const prefix = "reader-online-" + encodeURIComponent(sourceId);
        return (
          <column id={prefix} gap={4} width="full">
            <label color={theme().ink}>{source.title + " · " + source.url}</label>
            <Show when={source.refresh !== "refreshing" || hasActiveRefresh(source)}>
              <label id={prefix + "-refresh-state"} role="status">{subscriptionRefreshLabels[source.refresh]}</label>
            </Show>
            <Show when={source.revision !== null}>
              <label id={prefix + "-saved"}>{source.articles.length + " saved articles"}</label>
              <Show when={source.articles.length > 0}>
                <Action id={prefix + "-read-saved"} compact onClick={() => read(source)}>Read saved articles</Action>
              </Show>
            </Show>
            <Show when={actionableReview(source)} keyed>{review => (
              <row gap={8} flexWrap={true}>
                <Show when={review.phase === "declined"}>
                  <label id={prefix + "-review-state"} role="status">Access declined</label>
                </Show>
                <Show when={review.phase === "reviewing"}>
                  <label id={prefix + "-review-state"} role="status">Waiting for approval…</label>
                </Show>
                <Show when={canReview(source, review) && (source.site === "required" || source.site === "allowed")}>
                  <Action id={prefix + "-site"} compact disabled={props.pending || props.transferBusy}
                    onClick={() => send(source, review, {action:"review_subscription_site", sourceId, allow:source.site === "required"})}>
                    {source.site === "allowed" ? "Remove site access" : "Review site access"}
                  </Action>
                </Show>
                <Show when={source.site === "unavailable"}>
                  <label role="status" color={theme().muted}>Site access is unavailable.</label>
                </Show>
                <Show when={canReview(source, review) && (!source.site || source.site === "allowed")}>
                  <Action id={prefix + "-review"} compact disabled={props.pending || props.transferBusy}
                    onClick={() => send(source, review, { action: "review_subscription", sourceId })}>
                    {source.site ? "Review refresh" : "Review access"}
                  </Action>
                </Show>
                <Show when={!source.site && (review.phase === "reviewing" || review.phase === "refreshing")}>
                  <Action id={prefix + "-revoke"} compact disabled={props.pending}
                    onClick={() => send(source, review, { action: "revoke_subscription", sourceId })}>Revoke access</Action>
                </Show>
                <Show when={review.phase === "refreshing" && review.requestId} keyed>{requestId => (
                  <Action id={prefix + "-cancel"} compact disabled={props.pending}
                    onClick={() => send(source, review, { action: "cancel_subscription_refresh", sourceId, requestId })}>Cancel refresh</Action>
                )}</Show>
              </row>
            )}</Show>
          </column>
        );
      }}</For>
    </column>
  );
}

interface Article {
  id: string;
  title: string;
  pages?: readonly string[];
}

interface LocalFeed {
  source: "welcome" | "local" | "override";
  revision?: number;
  titleAnchor?: string | null;
  canOpen: boolean;
  pending: boolean;
  saveBusy?: boolean;
  notice?: string;
  status?: string | null;
  selectionError?: string | null;
  upgrade?: "available" | "confirm";
  upgradeTo?: 2 | 3;
  opml?: OpmlState;
  onlineSubscriptions?: OnlineSubscriptions;
  resourceReview?: unknown;
  resourceRecords?: unknown;
  subscriptionStorage?: unknown;
}

function feedFeedback(feed: LocalFeed | undefined) {
  switch (feed?.selectionError) {
    case null:
    case undefined: return feed?.status;
    case "noPicker": return "No file chooser is available on this system.";
    case "invalidEncoding": return "Choose a file encoded as UTF-8.";
    case "invalidContent": return "Choose a valid RSS or Atom feed.";
    case "denied": return "File access denied. Choose a file outside Cavetto’s private data.";
    case "unavailable": return "No file selected. The dialog closed or could not finish.";
    case "invalidFile": return "Choose a nonempty, regular local file without links or hidden names.";
    case "sizeLimit": return "Choose a feed no larger than 2 MiB.";
    case "unsupported": return "Choose an RSS or Atom file ending in .rss, .atom or .xml.";
    default: return "Could not read this file. Your reading list is unchanged.";
  }
}

interface FeedState {
  feed?: LocalFeed;
  articles: Article[];
  collectBlocked?: boolean;
  boardStorageDenied?: boolean;
  trackProgress?: boolean;
  progress?: { id: string; page: number } | null;
  openArticle?: string;
}

interface ReadingPosition {
  index: number;
  page: number;
}

// Canonical composition can span several pages. Identical decomposed
// scalars keep their relative order, even when other marks are reordered.
function composedHits(pages: readonly string[], raw: string, body: string, term: string, hit: number) {
  const letters = foldSearchWidth(raw);
  const origins = new Map<string, { pages: number[]; next: number }>();
  let page = 0;
  let end = pages[0]?.length ?? 0;
  let offset = 0;
  for (const letter of letters) {
    while (offset >= end && page + 1 < pages.length) end += pages[++page]?.length ?? 0;
    for (const part of letter.normalize("NFD")) {
      const origin = origins.get(part);
      if (origin) origin.pages.push(page);
      else origins.set(part, { pages: [page], next: 0 });
    }
    offset += letter.length;
  }
  const found = new Set<number>();
  offset = 0;
  for (const letter of letters.normalize("NFC")) {
    let first: number | undefined;
    for (const part of letter.normalize("NFD")) {
      const origin = origins.get(part);
      if (origin) {
        const source = origin.pages[origin.next++];
        first ??= source;
      }
    }
    offset += searchKey(letter).length;
    if (hit < offset && first !== undefined) {
      found.add(first);
      hit = body.indexOf(term, offset);
      if (hit < 0) break;
    }
  }
  return found;
}

// Host pages are slices of one continuous body. Search across page breaks,
// but never join articles or send a copy of the feed to the Scene.
function findPages(articles: readonly Article[], term: string) {
  const matches: ReadingPosition[] = [];
  if (!term) return matches;
  articles.forEach(({ pages }, index) => {
    if (!pages) return;
    const raw = pages.join("");
    const body = searchKey(raw);
    let hit = body.indexOf(term);
    if (hit < 0) return;
    const keys = pages.map(searchKey);
    if (keys.join("") !== body) {
      const found = composedHits(pages, raw, body, term, hit);
      pages.forEach((_, page) => { if (found.has(page)) matches.push({ index, page }); });
      return;
    }
    let end = 0;
    for (let page = 0; page < keys.length && hit >= 0; page++) {
      end += keys[page]?.length ?? 0;
      if (hit < end) {
        matches.push({ index, page });
        hit = body.indexOf(term, end);
      }
    }
  });
  return matches;
}

function PassageSearch(props: ReadingPosition & {
  articles: readonly Article[];
  prefix?: string;
  name?: string;
  open: boolean;
  disabled: boolean;
  onOpenChange: (open: boolean) => void;
  select: (index: number, page: number) => void;
}) {
  const prefix = props.prefix ?? "";
  const name = props.name ?? "Search article text";
  const [query, setQuery] = createSignal("");
  createEffect(() => props.open, open => { if (!open) setQuery(""); });
  const matches = createMemo(() => findPages(props.articles, searchKey(query().trim())));
  const current = createMemo(() =>
    matches().findIndex(hit => hit.index === props.index && hit.page === props.page));
  const canMove = () => matches().length > (current() < 0 ? 0 : 1);
  function move(next: boolean) {
    if (!canMove()) return;
    const hits = matches();
    const target = next
      ? hits.find(hit => hit.index > props.index || (hit.index === props.index && hit.page > props.page)) ?? hits[0]
      : hits.findLast(hit => hit.index < props.index || (hit.index === props.index && hit.page < props.page)) ?? hits.at(-1);
    if (target) props.select(target.index, target.page);
  }
  return (
    <column width={444} minWidth={0} maxWidth="full" gap={8}>
      <row align="center" gap={8}>
        <column minWidth={0} flexGrow={1} flexShrink={1}>
          <Input id={prefix + "passage-search"} theme={theme().name} name={name} disabled={props.disabled}
            placeholder={props.open ? name : "Article text"} value={query()} onInput={text => {
              if (!props.open) props.onOpenChange(true);
              setQuery(text);
            }} onChange={text => {
              if (!props.open || props.disabled || text !== query() || !text.trim()) return;
              move(true);
            }} />
        </column>
        {/* When the focused action leaves this row, Rune hands focus to its surviving field. */}
        <Show when={props.open} fallback={
          <Action id={prefix + "article-find"} compact quiet disabled={props.disabled}
            onClick={() => props.onOpenChange(true)}>Find text</Action>
        }>
          <Action id={prefix + "article-find"} compact quiet disabled={props.disabled}
            onClick={() => props.onOpenChange(false)}>Close search</Action>
        </Show>
      </row>
      <Show when={props.open && query()}>
        <row flexWrap={true} align="center" gap={8}>
          <FilterSummary id={prefix + "passage"} count={matches().length} onClear={() => setQuery("")} />
          <Show when={current() >= 0}>
            <label id={prefix + "passage-current"} color={theme().muted} fontSize={13}>
              {"This page · " + (current() + 1) + " / " + matches().length}
            </label>
          </Show>
          <Show when={canMove()}>
            <Button id={prefix + "passage-prev"} size="sm" variant="outline" theme={theme().name}
              name="Previous match" label="Previous match" disabled={props.disabled} onClick={() => move(false)} />
            <Button id={prefix + "passage-next"} size="sm" variant="outline" theme={theme().name}
              name="Next match" label="Next match" disabled={props.disabled} onClick={() => move(true)} />
          </Show>
        </row>
      </Show>
    </column>
  );
}

let prepareDelivery: (value: unknown) => unknown = () => null;
start<FeedState>({ articles: [] }, (state, request) => {
  const [size, setSize] = createSignal(18);
  type Panel = "titles" | "recovery" | "text" | "source";
  const [panel, setPanel] = createSignal<Panel>();
  const toggle = (next: Panel) => setPanel(value => value === next ? undefined : next);
  const feed = () => state().feed;
  const feedback = createMemo(() => feedFeedback(feed()));
  const choosing = () => !!feed()?.pending || feed()?.upgrade === "confirm";
  const sourceBusy = () => choosing() || !!feed()?.saveBusy;
  const updateSubscriptions = () => feed()?.upgradeTo === 3;
  const retiredSubscriptionRequests = new Map<string, Set<string>>();
  function retireSubscriptionRequest(sourceId: string, requestId: string) {
    let requests = retiredSubscriptionRequests.get(sourceId);
    if (!requests) {
      requests = new Set();
      retiredSubscriptionRequests.set(sourceId, requests);
    }
    requests.add(requestId);
  }
  const resourceReview = createMemo(() => readResourceReview(feed()?.resourceReview, readerResourceReviewDeclaration));
  const transferBusy = createMemo(() => feed()?.resourceRecords !== undefined &&
    Array.from(resourceReview()?.values() ?? []).some(row => row.phase === "reviewing" || row.phase === "refreshing"));
  const sourceLocked = () => panel() !== "source" || sourceBusy() || transferBusy();
  const canOpenFeed = () => feed()?.canOpen && (!feed()?.upgrade || (updateSubscriptions() && feed()?.upgrade === "available"))
    && feed()?.source !== "override";
  function openFeed() {
    flush();
    if (canOpenFeed() && !sourceLocked()) request("open_feed");
  }
  const onlineSubscriptions = createMemo<OnlineSubscriptionState>(previous => {
    const current = feed();
    if (current?.resourceRecords !== undefined) {
      const directory = current.source !== "override" && !current.opml?.unavailable ? current.opml?.catalog : undefined;
      return registeredSubscriptions(directory, resourceReview(), current.resourceRecords);
    }
    const legacy = previous?.sources.some(row => row.site !== undefined) ? undefined : previous;
    return mergeOnlineSubscriptions(legacy, current?.onlineSubscriptions, retiredSubscriptionRequests, resourceReview());
  });
  prepareDelivery = value => {
    flush();
    if (feed()?.resourceRecords === undefined) return null;
    return prepareResource(value, onlineSubscriptions(), retiredSubscriptionRequests);
  };
  const storageConsent = () => feed()?.resourceRecords === undefined ? feed()?.subscriptionStorage : undefined;
  const [cachedSubscriptions, setCachedSubscriptions] = createSignal<ReturnType<typeof readSubscriptionCache>>(new Map());
  createEffect(() => ({consent: storageConsent(), state: onlineSubscriptions(), reviews: resourceReview()}),
    ({consent, state, reviews}) => {
      setCachedSubscriptions(readSubscriptionCache(consent, state, reviews));
    });
  const visibleSubscriptions = createMemo(() =>
    withSubscriptionCache(storageConsent(), onlineSubscriptions(), resourceReview(), cachedSubscriptions()));
  const [onlineReading, setOnlineReading] = createSignal<OnlineReading>({ positions: new Map() });
  createEffect(() => onlineSubscriptions().sources, sources => {
    setOnlineReading(previous => {
      const {sourceKey, positions} = previous;
      if (sourceKey === undefined || sources.some(source => subscriptionKey(source) === sourceKey)) return previous;
      return { positions };
    });
  });
  // Keep the visible article (including the first implicit selection) on
  // reorder or refresh. Only a committed source change starts a new list.
  type Cursor = { article: Article; page: number; explicit: boolean };
  const [cursor, setCursor] = createSignal<Cursor | "missing">();
  const source = () => (feed()?.source ?? "embedded") + "/" + (feed()?.revision ?? 0);
  const [passageSource, setPassageSource] = createSignal(Symbol());
  let previousSource = source();
  // Ambiguous identities cannot address a checkpoint or a collection.
  // Use one filtered sequence for recovery, navigation and the title picker.
  const articles = createMemo(() => {
    const entries = state().articles;
    const counts = new Map<string, number>();
    for (const entry of entries) counts.set(entry.id, (counts.get(entry.id) ?? 0) + 1);
    return entries.filter(entry => counts.get(entry.id) === 1);
  });
  function sameArticle(entry: Article, prior: Article) {
    return entry === prior || (entry.id === prior.id && entry.title === prior.title
      && (entry.pages?.length ?? 0) === (prior.pages?.length ?? 0)
      && (entry.pages ?? []).every((text, page) => text === prior.pages?.[page]));
  }
  const index = createMemo(() => {
    const current = cursor();
    if (!current) return 0;
    if (current === "missing") return -1;
    return articles().findIndex(entry => sameArticle(entry, current.article));
  });
  let seenPayload: FeedState | undefined;
  createEffect(() => ({
    current: cursor(), first: articles()[0], position: index(), key: source(), payload: state(), entries: articles(),
  }), ({ current, first, position, key, payload, entries }) => {
    if (payload !== seenPayload) {
      const prior = seenPayload;
      seenPayload = payload;
      // A picker can issue a new revision for the same local document. The
      // index already checks the current article's identity, title and pages.
      const changed = previousSource !== key;
      const reopened = changed && prior?.feed?.source === "local" && payload.feed?.source === "local"
        && current && current !== "missing" && position >= 0
        && prior.articles.length === payload.articles.length
        && prior.articles.every((entry, i) => entry.id === payload.articles[i]?.id);
      // A new list can retain the visible article. Retire queued search input
      // with its list, keeping the field through ordinary passage navigation.
      if (changed && current && !reopened) setPassageSource(Symbol());
      const openId = payload.openArticle;
      if (openId) {
        const match = entries.find(entry => entry.id === openId);
        if (match) {
          const reading = payload.progress;
          const page = reading && reading.id === match.id
            && Number.isSafeInteger(reading.page)
            && reading.page >= 0
            && reading.page < (match.pages?.length ?? 0) ? reading.page : 0;
          if (payload.feed && (payload.feed.pending || payload.feed.upgrade === "confirm")) {
            setPanel("source");
          } else {
            setPanel(undefined);
          }
          previousSource = key;
          setCursor({ article: match, page, explicit: true });
          return;
        }
      }
      if (reopened) {
        previousSource = key;
        return;
      }
    }
    if (previousSource !== key || (!current && first)) {
      previousSource = key;
      setPanel(value => value === "source" ? value : undefined);
      setCursor(first ? { article: first, page: 0, explicit: false } : undefined);
    } else if (current && current !== "missing" && position < 0) {
      // Never move a pending Add to board to another article at the same index.
      setCursor("missing");
    }
  });
  const page = () => {
    const current = cursor();
    return current && current !== "missing" && current.page < pages().length ? current.page : 0;
  };
  const article = () => articles()[index()];
  const pages = () => article()?.pages || [];
  // A selection belongs to this source, article and page, even when text matches.
  const bodyBinding = createMemo(() => JSON.stringify([source(), article()?.id, page(), pages()[page()] ?? ""]));
  type Resume = { source: string; article: Article; page: number };
  const resume = createMemo<Resume | undefined>(previous => {
    const { progress } = state();
    const entries = articles();
    const current = cursor();
    if (!progress || (current && current !== "missing" && current.explicit)) return;
    const target = entries.findIndex(item => item.id === progress.id);
    const length = entries[target]?.pages?.length || 1;
    if (target < 0 || !Number.isSafeInteger(progress.page) || progress.page < 0
      || progress.page >= length || (target === index() && progress.page === page())) return;
    const entry = entries[target];
    if (!entry) return;
    const key = source();
    if (previous && previous.source === key && previous.page === progress.page
      && sameArticle(entry, previous.article)) return previous;
    return { source: key, article: entry, page: progress.page };
  });
  function continueReading(binding: Resume) {
    flush();
    if (resume() !== binding) return;
    const target = articles().findIndex(entry => sameArticle(entry, binding.article));
    if (target >= 0) select(target, binding.page);
  }
  const select = (target: number, nextPage: number) => {
    const entry = articles()[target];
    if (!entry) return;
    if (nextPage < 0 || nextPage >= (entry.pages?.length || 1)) return;
    if (cursor() === "missing" && (panel() === "titles" || panel() === "recovery")) setPanel(undefined);
    setCursor({ article: entry, page: nextPage, explicit: true });
    if (state().trackProgress) request("read_progress", { id: entry.id, page: nextPage });
  };
  // A press belongs to the article in this source revision, independent of the page.
  const articleKey = (entry: Article) => JSON.stringify([source(), entry.id]);
  const articleTitles = createMemo(() => panel() === "titles" || panel() === "recovery"
    ? mediaTitles(articles().map(entry => ({ id: entry.id, name: entry.title })))
    : undefined);
  const collectBinding = createMemo(() => {
    const entry = article();
    return entry && (state().collectBlocked ? "blocked" : articleKey(entry));
  });
  function collect(binding: string) {
    flush();
    const current = article();
    if (current && !state().collectBlocked && articleKey(current) === binding) {
      request("collect", { id: current.id });
    }
  }
  // No current article pins this list. Retire its controls if any candidate changes.
  type Recovery = { source: string; entries: Article[]; busy: boolean };
  const recovery = createMemo<Recovery | undefined>(previous => {
    if (cursor() !== "missing" || !articles().length) return;
    const entries = articles();
    const key = source();
    const busy = choosing();
    if (previous && previous.source === key && previous.busy === busy
      && previous.entries.length === entries.length
      && entries.every((entry, i) => sameArticle(entry, previous.entries[i]!))) return previous;
    return { source: key, entries, busy };
  });
  function openFirst(binding: Recovery) {
    flush();
    if (!choosing() && recovery() === binding) select(0, 0);
  }
  function canChooseTitle(binding?: Recovery) {
    flush();
    return !choosing() && articles().length > 1 && (binding ? recovery() === binding : !!article());
  }
  const move = (delta: number) => {
    const n = articles().length;
    if (n > 1) select((index() + delta + n) % n, 0);
  };
  let lastTitle: { source: string; id: string } | undefined;
  const titles = {
    restore() {
      const id = lastTitle?.source === source() ? lastTitle.id : feed()?.titleAnchor;
      return articles().findIndex(item => item.id === id);
    },
    remember(item: Article) {
      if (lastTitle?.source === source() && lastTitle.id === item.id) return;
      lastTitle = { source: source(), id: item.id };
      request("title_anchor", { id: item.id });
    },
  };
  const titlePanel = (binding?: Recovery): Panel => binding ? "recovery" : "titles";
  function TitlesButton(props: { recovery?: Recovery }) {
    return (
      <Action id="article-titles" compact quiet disabled={choosing()} onClick={() => {
        if (canChooseTitle(props.recovery)) toggle(titlePanel(props.recovery));
      }}>
        {panel() === titlePanel(props.recovery) ? "Close" : "Titles"}
      </Action>
    );
  }
  function TitleList(props: { recovery?: Recovery }) {
    return (
      <Show when={panel() === titlePanel(props.recovery)}>
        <WorkList id="article" items={articles()} selected={article()} itemKey={articleKey}
          viewport={props.recovery || feed()?.titleAnchor === undefined ? undefined : titles}
          title={(entry: Article) => entry.title} placeholder="Search article titles"
          rowLabel={(entry: Article) => articleTitles()?.get(entry.id)?.row ?? compactListTitle(entry.title)}
          beforePick={() => canChooseTitle(props.recovery) && panel() === titlePanel(props.recovery)}
          onPick={(_, target) => select(target, 0)} />
      </Show>
    );
  }
  const fraction = () => articles().length ? (index() + 1) / articles().length : 0;
  return (
    <column id="reader" gap={12} minWidth={0} width="full" flexShrink={0}>
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>Feed reader</Heading>
        <Show when={feed()}>
          <Action id="reader-source-menu" compact disabled={choosing()} onClick={() => toggle("source")}>
            {panel() === "source" ? "Close" : "Source"}
          </Action>
        </Show>
        <Show when={resume()} keyed>
          {saved => <Action id="article-resume" onClick={() => continueReading(saved)}>
            Continue reading
          </Action>}
        </Show>
      </row>
      <Show when={panel() === "source" && feed()}>
        <column id="reader-feed" width="full" minWidth={0} gap={8} padding={10} radius={12} background={theme().group}>
          <label id="reader-feed-source" width="full" fontWeight="bold" color={theme().ink}>
            {feed()?.source === "override" ? "Session feed" : feed()?.source === "local" ? "Local feed" : "Welcome feed"}
          </label>
          <Show when={feed()?.notice}>
            <label id="reader-feed-notice" width="full" color={theme().muted}>{feed()?.notice}</label>
          </Show>
          <Show when={feed()?.upgrade === "available" && !updateSubscriptions()}>
            <Action id="reader-feed-upgrade" compact onClick={() => request("review_feed_update")}>
              Enable local feeds
            </Action>
          </Show>
          <Show when={feed()?.upgrade === "available" && updateSubscriptions()}>
            <Action id="reader-subscriptions-upgrade" compact disabled={sourceBusy()}
              onClick={() => request("review_subscription_update")}>Review subscription update</Action>
          </Show>
          <Show when={feed()?.upgrade === "confirm"}>
            <label id="reader-feed-policy" width="full" color={theme().warn}>
              {updateSubscriptions()
                ? "Reader can store articles in private storage for offline reading. You choose which sites to allow and approve each refresh. Updating keeps local feeds and turns off sharing with Board. Allow Reader again in Apps to share."
                : "Reader will ask you to choose one file at a time. The update keeps your data and turns off sharing with Board. To share again, allow Reader in Apps."}
            </label>
            <row gap={8} flexWrap={true}>
              <Action id="reader-feed-cancel" compact onClick={() => request("cancel_feed_update")}>Cancel</Action>
              <Show when={updateSubscriptions()}>
                <Action id="reader-subscriptions-confirm" compact primary
                  onClick={() => request("confirm_subscription_update")}>Update Reader</Action>
              </Show>
              <Show when={!updateSubscriptions()}>
                <Action id="reader-feed-confirm" compact primary onClick={() => request("confirm_feed_update")}>
                  Update Reader
                </Action>
              </Show>
            </row>
          </Show>
          <Show when={canOpenFeed()}>
            <Action id="reader-open-feed" compact primary disabled={sourceLocked()} onClick={openFeed}>
              {feed()?.pending ? "Choosing file…" : feed()?.saveBusy ? "Saving…" : "Open feed"}
            </Action>
          </Show>
          <SubscriptionPanel value={feed()?.opml} pending={sourceLocked()} request={request} />
          <Show when={!updateSubscriptions() || !!visibleSubscriptions().sources.length}>
            <OnlineSubscriptionPanel value={visibleSubscriptions()} resourceReview={resourceReview()}
              pending={sourceBusy()} request={request}
              transferBusy={transferBusy()} reading={onlineReading()} setReading={setOnlineReading}
              retireRequest={retireSubscriptionRequest}
              isRequestRetired={(sourceId, requestId) => retiredSubscriptionRequests.get(sourceId)?.has(requestId) === true} />
          </Show>
          <Show when={feedback()}>
            <label id="reader-feed-status" width="full" color={theme().ink}>{feedback()}</label>
          </Show>
        </column>
      </Show>
      <Show when={article()} fallback={
        <Show when={articles().length > 0} fallback={
          <label id="reader-empty" color={theme().muted}>The local feed contains no readable articles.</label>
        }>
          <column gap={8}>
            <label id="article-missing" color={theme().warn}>This article is no longer in the feed.</label>
            <Show when={recovery()} keyed>
              {binding => (
                <column gap={8} minWidth={0} width="full">
                  <Action id="article-open-first" disabled={choosing()} onClick={() => openFirst(binding)}>Open first article</Action>
                  <Show when={articles().length > 1}>
                    <TitlesButton recovery={binding} />
                    <TitleList recovery={binding} />
                  </Show>
                </column>
              )}
            </Show>
          </column>
        </Show>
      }>
        <row id="reading-desk" minWidth={0} width="full" gap={12} flexWrap={true} align="start">
          <Show when={articles().length > 1}>
            <column minWidth={236} width={260} flexGrow={1} flexShrink={1} radius={12}
              padding={8} gap={10} background={theme().group}>
              <row flexWrap={true} align="center" justify="between" gap={6}>
                <Action id="article-prev" compact onClick={() => move(-1)}>Previous</Action>
                <column align="center" gap={4}>
                  <label color={theme().muted} fontSize={13}>{index() + 1 + " / " + articles().length}</label>
                  <panel width={32} height={2} radius={1} background={theme().line} align="start">
                    <Animated id="reader-progress" prop="width" height={2} radius={1} background={theme().ink}
                      width={32 * fraction()} value={32 * fraction()} duration={180} easing="ease_out" />
                  </panel>
                </column>
                <Action id="article-next" compact onClick={() => move(1)}>Next</Action>
                <TitlesButton />
              </row>
              <TitleList />
            </column>
          </Show>
          <column width={396} flexGrow={4} flexShrink={1} minWidth={236} gap={12}>
            <label id="article-title" selectable width="full" fontSize={24} fontWeight="bold" color={theme().ink}>
              {article()?.title || ""}
            </label>
            {/* Keep the title above the search field in a narrow split pane. */}
            <Show when={passageSource()} keyed>{_source => (
              <PassageSearch articles={articles()} index={index()} page={page()} select={select}
                disabled={choosing()} open={panel() === "text"} onOpenChange={open => setPanel(open ? "text" : undefined)} />
            )}</Show>
            <row justify="between" align="center" flexWrap={true} gap={8}>
              <ReadingSize id="article" size={size()} onChange={setSize} />
              {/* Retire held presses across a storage or sharing decision, keeping the reading cursor. */}
              <Show when={collectBinding()} keyed>
                {binding => (
                  <Action id="collect" primary compact disabled={binding === "blocked"}
                    onClick={() => collect(binding)}>Add to board</Action>
                )}
              </Show>
            </row>
            <Show when={state().collectBlocked === true}>
              <label id="collect-blocked" width="full" color={theme().warn}>
                {state().boardStorageDenied
                  ? "Board storage access is unavailable. You can still read articles."
                  : "Article sharing is off. Review access in Apps."}
              </label>
            </Show>
            <row flexWrap={true} align="center" gap={8}>
              <Show when={pages().length > 1}
                fallback={<label id="article-page" color={theme().muted}>Page 1 / 1</label>}>
                <Action id="article-page-prev" compact disabled={page() === 0}
                  onClick={() => select(index(), page() - 1)}>Back a page</Action>
                <Action id="article-page" compact disabled={page() + 1 >= pages().length}
                  onClick={() => select(index(), page() + 1)}>
                  {"Next page · " + (page() + 1) + " / " + pages().length}
                </Action>
                <Show when={bodyBinding()} keyed>{binding => (
                  <ReadingJump id="article-jump" unit="Page" count={pages().length} position={page()}
                    disabled={choosing()} onJump={target => {
                      if (bodyBinding() === binding && !choosing() && article()) select(index(), target);
                    }} />
                )}</Show>
              </Show>
            </row>
            <Show when={bodyBinding()} keyed>{_binding => (
              <label id="article-body" selectable width="full" fontSize={size()} color={theme().ink}>{pages()[page()] || ""}</label>
            )}</Show>
          </column>
        </row>
      </Show>
    </column>
  );
}, {prepare_resource:value => prepareDelivery(value)});
