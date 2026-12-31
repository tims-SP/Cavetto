// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import { start, Heading, Action, searchKey, theme } from "./app.tsx";
import { registerMessages, t } from "./i18n.ts";
import { FilterSummary, ReadingSize, WorkList } from "./work-list.tsx";
import { Input } from "../../packages/ui-kit/solid/index.js";
import { Animated } from "../../packages/ui-kit/solid/motion.jsx";
import { Show, createEffect, createMemo, createSignal } from "solid-js";

interface Article {
  id: string;
  title: string;
  pages?: string[];
}

interface LocalFeed {
  source: "welcome" | "local" | "override";
  revision?: number;
  titleAnchor?: string | null;
  canOpen: boolean;
  pending: boolean;
  notice?: string;
  status?: string | null;
  selectionError?: string | null;
  upgrade?: "available" | "confirm";
}

function feedFeedback(feed: LocalFeed | undefined) {
  switch (feed?.selectionError) {
    case null:
    case undefined: return feed?.status;
    case "noPicker": return t("No file chooser is available on this system.");
    case "invalidEncoding": return t("Choose a file encoded as UTF-8.");
    case "invalidContent": return t("Choose a valid RSS or Atom feed.");
    case "denied": return t("File access denied. Choose a file outside Cavetto’s private data.");
    case "unavailable": return t("No file selected. The dialog closed or could not finish.");
    case "invalidFile": return t("Choose a nonempty, regular local file without links or hidden names.");
    case "sizeLimit": return t("Choose a feed no larger than 2 MiB.");
    case "unsupported": return t("Choose an RSS or Atom file ending in .rss, .atom or .xml.");
    default: return t("Could not read this file. Your reading list is unchanged.");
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

// Host pages are slices of one continuous body. Search across page breaks,
// but never join articles or send a copy of the feed to the Scene.
function findPages(articles: readonly Article[], term: string) {
  const matches: ReadingPosition[] = [];
  if (!term) return matches;
  articles.forEach(({ pages }, index) => {
    if (!pages) return;
    const body = searchKey(pages.join(""));
    let hit = body.indexOf(term);
    let end = 0;
    for (let page = 0; page < pages.length && hit >= 0; page++) {
      const previous = pages[page - 1] ?? "";
      // Include the seam when a combining mark starts the next page.
      end += searchKey(previous + pages[page]).length - searchKey(previous).length;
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
  select: (index: number, page: number) => void;
}) {
  const [query, setQuery] = createSignal("");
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
    <column width="full" minWidth={0} gap={8} padding={10} radius={12} background={theme().group}>
      <Input id="passage-search" autoFocus theme={theme().name} name={t("Search article text")}
        placeholder={t("Search article text")} value={query()} onInput={setQuery} />
      <Show when={query()}>
        <row flexWrap={true} align="center" gap={8}>
          <FilterSummary id="passage" count={matches().length} onClear={() => setQuery("")} />
          <Show when={current() >= 0}>
            <label id="passage-current" color={theme().muted} fontSize={13}>
              {t("This page · {page} / {total}", { page: current() + 1, total: matches().length })}
            </label>
          </Show>
          <Show when={canMove()}>
            <Action id="passage-prev" compact onClick={() => move(false)}>Previous match</Action>
            <Action id="passage-next" compact onClick={() => move(true)}>Next match</Action>
          </Show>
        </row>
      </Show>
    </column>
  );
}

start<FeedState>({ articles: [] }, (state, request) => {
  const [size, setSize] = createSignal(18);
  type Panel = "titles" | "text" | "source";
  const [panel, setPanel] = createSignal<Panel>();
  const toggle = (next: Panel) => setPanel(value => value === next ? undefined : next);
  const feed = () => state().feed;
  const feedback = createMemo(() => feedFeedback(feed()));
  const choosing = () => !!feed()?.pending || feed()?.upgrade === "confirm";
  // Keep the visible article (including the first implicit selection) on
  // reorder or refresh. Only a committed source change starts a new list.
  type Cursor = { article: Article; page: number; explicit: boolean };
  const [cursor, setCursor] = createSignal<Cursor | "missing">();
  const source = () => (feed()?.source ?? "embedded") + "/" + (feed()?.revision ?? 0);
  let previousSource = source();
  // Ambiguous identities cannot address a checkpoint or a collection.
  // Use one filtered sequence for recovery, navigation and the title picker.
  const articles = createMemo(() => {
    const entries = state().articles;
    const counts = new Map<string, number>();
    for (const entry of entries) counts.set(entry.id, (counts.get(entry.id) ?? 0) + 1);
    return entries.filter(entry => counts.get(entry.id) === 1);
  });
  const index = createMemo(() => {
    const current = cursor();
    if (!current) return 0;
    if (current === "missing") return -1;
    const prior = current.article;
    const entries = articles();
    const found = entries.findIndex(entry => entry.id === prior.id);
    if (found < 0) return -1;
    const entry = entries[found]!;
    return entry.title === prior.title
      && (entry.pages?.length ?? 0) === (prior.pages?.length ?? 0)
      && (entry.pages ?? []).every((text, page) => text === prior.pages?.[page]) ? found : -1;
  });
  let seenPayload: FeedState | undefined;
  createEffect(() => ({
    current: cursor(), first: articles()[0], position: index(), key: source(), payload: state(), entries: articles(),
  }), ({ current, first, position, key, payload, entries }) => {
    if (payload !== seenPayload) {
      const prior = seenPayload;
      seenPayload = payload;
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
      // A picker may issue a new revision for the same local document.
      // The index already checks the current ID is unique and its title and
      // pages still match. A different list or order must still start fresh.
      if (previousSource !== key && prior?.feed?.source === "local" && payload.feed?.source === "local"
        && current && current !== "missing" && position >= 0
        && prior.articles.length === payload.articles.length
        && prior.articles.every((entry, i) => entry.id === payload.articles[i]?.id)) {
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
  const resume = () => {
    const { progress } = state();
    const entries = articles();
    const current = cursor();
    if (!progress || (current && current !== "missing" && current.explicit)) return;
    const target = entries.findIndex(item => item.id === progress.id);
    const length = entries[target]?.pages?.length || 1;
    if (target < 0 || !Number.isSafeInteger(progress.page) || progress.page < 0
      || progress.page >= length || (target === index() && progress.page === page())) return;
    return { index: target, page: progress.page };
  };
  const select = (target: number, nextPage: number) => {
    const entry = articles()[target];
    if (!entry) return;
    if (nextPage < 0 || nextPage >= (entry.pages?.length || 1)) return;
    setCursor({ article: entry, page: nextPage, explicit: true });
    if (state().trackProgress) request("read_progress", { id: entry.id, page: nextPage });
  };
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
  const fraction = () => articles().length ? (index() + 1) / articles().length : 0;
  return (
    <column id="reader" gap={12} minWidth={0} width="full" flexShrink={0}>
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>Feed reader</Heading>
        <Show when={article()}>
          <Action id="article-find" compact quiet disabled={choosing()} onClick={() => toggle("text")}>
            {panel() === "text" ? "Close search" : "Find text"}
          </Action>
        </Show>
        <Show when={feed()}>
          <Action id="reader-source-menu" compact disabled={choosing()} onClick={() => toggle("source")}>
            {panel() === "source" ? "Close" : "Source"}
          </Action>
        </Show>
        <Show when={resume()}>
          {saved => <Action id="article-resume" onClick={() => select(saved().index, saved().page)}>
            Continue reading
          </Action>}
        </Show>
      </row>
      <Show when={panel() === "source" && feed()}>
        <column id="reader-feed" width="full" minWidth={0} gap={8} padding={10} radius={12} background={theme().group}>
          <label id="reader-feed-source" width="full" fontWeight="bold" color={theme().ink}>
            {t(feed()?.source === "override" ? "Session feed" : feed()?.source === "local" ? "Local feed" : "Welcome feed")}
          </label>
          <Show when={feed()?.notice}>
            <label id="reader-feed-notice" width="full" color={theme().muted}>{feed()?.notice}</label>
          </Show>
          <Show when={feed()?.upgrade === "available"}>
            <Action id="reader-feed-upgrade" compact onClick={() => request("review_feed_update")}>
              Enable local feeds
            </Action>
          </Show>
          <Show when={feed()?.upgrade === "confirm"}>
            <label id="reader-feed-policy" width="full" color={theme().warn}>
              {t("{reader} will ask you to choose one file at a time. The update keeps your data and turns off sharing with {board}. To share again, allow {reader} in Apps.", {
                reader: t("Reader"),
                board: t("Board"),
              })}
            </label>
            <row gap={8} flexWrap={true}>
              <Action id="reader-feed-cancel" compact onClick={() => request("cancel_feed_update")}>Cancel</Action>
              <Action id="reader-feed-confirm" compact primary onClick={() => request("confirm_feed_update")}>
                Update Reader
              </Action>
            </row>
          </Show>
          <Show when={feed()?.canOpen && !feed()?.upgrade && feed()?.source !== "override"}>
            <Action id="reader-open-feed" compact primary disabled={!!feed()?.pending}
              onClick={() => request("open_feed")}>
              {feed()?.pending ? "Choosing file…" : "Open feed"}
            </Action>
          </Show>
          <Show when={feedback()}>
            <label id="reader-feed-status" width="full" color={theme().ink}>{feedback()}</label>
          </Show>
        </column>
      </Show>
      <Show when={article()} fallback={
        <Show when={articles().length > 0} fallback={
          <label id="reader-empty" color={theme().muted}>{t("The local feed contains no readable articles.")}</label>
        }>
          <column gap={8}>
            <label id="article-missing" color={theme().warn}>{t("This article is no longer in the feed.")}</label>
            <Action id="article-open-first" onClick={() => select(0, 0)}>Open first article</Action>
          </column>
        </Show>
      }>
        <Show when={panel() === "text"}>
          <PassageSearch articles={articles()} index={index()} page={page()} select={select} />
        </Show>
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
                <Action id="article-titles" compact quiet disabled={choosing()} onClick={() => toggle("titles")}>
                  {panel() === "titles" ? "Close" : "Titles"}
                </Action>
              </row>
              <Show when={panel() === "titles"}>
                <WorkList id="article" items={articles()} selected={article()}
                  viewport={feed()?.titleAnchor === undefined ? undefined : titles}
                  title={(entry: Article) => entry.title} placeholder={t("Search article titles")}
                  onPick={(_, target) => select(target, 0)} />
              </Show>
            </column>
          </Show>
          <column width={396} flexGrow={4} flexShrink={1} minWidth={236} gap={12}>
            <label id="article-title" width="full" fontSize={24} fontWeight="bold" color={theme().ink}>
              {article()?.title || ""}
            </label>
            <row justify="between" align="center" flexWrap={true} gap={8}>
              <ReadingSize id="article" size={size()} onChange={setSize} />
              <Action id="collect" primary compact disabled={state().collectBlocked === true}
                onClick={() => request("collect", { id: article()?.id })}>Add to board</Action>
            </row>
            <Show when={state().collectBlocked === true}>
              <label id="collect-blocked" width="full" color={theme().warn}>
                {state().boardStorageDenied
                  ? t("{board} storage access is unavailable. You can still read articles.", { board: t("Board") })
                  : t("Article sharing is off. Review access in Apps.")}
              </label>
            </Show>
            <row flexWrap={true} align="center" gap={8}>
              <Show when={pages().length > 1}
                fallback={<label id="article-page" color={theme().muted}>
                  {t("Page {page} / {total}", { page: 1, total: 1 })}
                </label>}>
                <Action id="article-page-prev" compact disabled={page() === 0}
                  onClick={() => select(index(), page() - 1)}>Back a page</Action>
                <Action id="article-page" compact disabled={page() + 1 >= pages().length}
                  onClick={() => select(index(), page() + 1)}>
                  {t("Next page · {page} / {total}", { page: page() + 1, total: pages().length })}
                </Action>
              </Show>
            </row>
            <label id="article-body" width="full" fontSize={size()} color={theme().ink}>{pages()[page()] || ""}</label>
          </column>
        </row>
      </Show>
    </column>
  );
});

registerMessages("zh-CN", {
  "Reader": "阅读器",
  "Board": "看板",
  "Feed reader": "订阅阅读器",
  "No file chooser is available on this system.": "此系统上没有可用的文件选择器。",
  "Choose a file encoded as UTF-8.": "请选择采用 UTF-8 编码的文件。",
  "Choose a valid RSS or Atom feed.": "请选择有效的 RSS 或 Atom 订阅源。",
  "File access denied. Choose a file outside Cavetto’s private data.": "文件访问被拒绝。请选择 Cavetto 私有数据之外的文件。",
  "No file selected. The dialog closed or could not finish.": "未选择文件。对话框已关闭或未能完成。",
  "Choose a nonempty, regular local file without links or hidden names.": "请选择非空、常规的本地文件，且不含链接或隐藏名称。",
  "Choose a feed no larger than 2 MiB.": "请选择不超过 2 MiB 的订阅源。",
  "Choose an RSS or Atom file ending in .rss, .atom or .xml.": "请选择以 .rss、.atom 或 .xml 结尾的 RSS 或 Atom 文件。",
  "Could not read this file. Your reading list is unchanged.": "无法读取此文件。你的阅读列表保持不变。",
  "Search article text": "搜索文章文本",
  "This page · {page} / {total}": "本页 · {page} / {total}",
  "Previous match": "上一个匹配",
  "Next match": "下一个匹配",
  "Close search": "关闭搜索",
  "Find text": "查找文本",
  "Close": "关闭",
  "Source": "来源",
  "Continue reading": "继续阅读",
  "Session feed": "会话订阅源",
  "Local feed": "本地订阅源",
  "Welcome feed": "欢迎订阅源",
  "Enable local feeds": "启用本地订阅源",
  "{reader} will ask you to choose one file at a time. The update keeps your data and turns off sharing with {board}. To share again, allow {reader} in Apps.": "{reader}会要求你每次选择一个文件。此次更新会保留你的数据，并关闭与{board}的分享。如需再次分享，请在应用中允许{reader}。",
  "Cancel": "取消",
  "Update Reader": "更新阅读器",
  "Choosing file…": "正在选择文件…",
  "Open feed": "打开订阅源",
  "The local feed contains no readable articles.": "本地订阅源中没有可读的文章。",
  "This article is no longer in the feed.": "这篇文章已不在订阅源中。",
  "Open first article": "打开第一篇文章",
  "Previous": "上一个",
  "Next": "下一个",
  "Titles": "标题",
  "Search article titles": "搜索文章标题",
  "Add to board": "添加到看板",
  "{board} storage access is unavailable. You can still read articles.": "{board}存储访问不可用。你仍可以阅读文章。",
  "Article sharing is off. Review access in Apps.": "文章分享已关闭。请在应用中检查访问权限。",
  "Page {page} / {total}": "第 {page} / {total} 页",
  "Back a page": "上一页",
  "Next page · {page} / {total}": "下一页 · {page} / {total}",
});
