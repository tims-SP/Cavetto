// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import { start, Heading, Action, theme } from "./app.tsx";
import { ReadingSize, WorkList } from "./work-list.tsx";
import { Animated } from "../../packages/ui-kit/solid/motion.jsx";
import { Show, createMemo, createSignal } from "solid-js";

interface Article {
  id: string;
  title: string;
  pages?: string[];
}

interface LocalFeed {
  source: "welcome" | "local" | "override";
  canOpen: boolean;
  pending: boolean;
  notice?: string;
  status?: string;
  upgrade?: "available" | "confirm";
}

interface FeedState {
  feed?: LocalFeed;
  articles: Article[];
  collectBlocked?: boolean;
  trackProgress?: boolean;
  progress?: { id: string; page: number } | null;
}

start<FeedState>({ articles: [] }, (state, request) => {
  const [size, setSize] = createSignal(18);
  const [titles, setTitles] = createSignal(false);
  const [sources, setSources] = createSignal(false);
  const feed = () => state().feed;
  // Keep the cursor through theme and permission updates, but never apply
  // a previous collection's article index to a replacement feed.
  const identity = createMemo(() => state().articles.map(entry => entry.id).join("."));
  const [selected, setCursor] = createSignal<{ id: string; page: number; feed: string }>();
  const cursor = () => selected()?.feed === identity() ? selected() : undefined;
  const index = () => Math.max(0, state().articles.findIndex(entry => entry.id === cursor()?.id));
  const page = () => {
    const selected = cursor();
    return selected?.id === article()?.id && selected && selected.page < pages().length ? selected.page : 0;
  };
  const article = () => state().articles[index()];
  const pages = () => article()?.pages || [];
  const resume = () => {
    const { articles, progress } = state();
    if (!progress || cursor()) return;
    const target = articles.findIndex(item => item.id === progress.id);
    const length = articles[target]?.pages?.length || 1;
    if (target < 0 || !Number.isSafeInteger(progress.page) || progress.page < 0
      || progress.page >= length || (target === index() && progress.page === page())) return;
    return { index: target, page: progress.page };
  };
  const select = (target: number, nextPage: number) => {
    const entry = state().articles[target];
    if (!entry || nextPage < 0 || nextPage >= (entry.pages?.length || 1)) return;
    setCursor({ id: entry.id, page: nextPage, feed: identity() });
    if (state().trackProgress) request("read_progress", { id: entry.id, page: nextPage });
  };
  const move = (delta: number) => {
    const n = state().articles.length;
    if (n > 1) select((index() + delta + n) % n, 0);
  };
  const fraction = () => state().articles.length ? (index() + 1) / state().articles.length : 0;
  return (
    <column id="reader" gap={12} minWidth={0} width="full" flexShrink={0}>
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>Feed reader</Heading>
        <Show when={feed()}>
          <Action id="reader-source-menu" compact disabled={!!feed()?.pending || feed()?.upgrade === "confirm"}
            onClick={() => { setTitles(false); setSources(!sources()); }}>
            {sources() ? "Close" : "Source"}
          </Action>
        </Show>
        <Show when={resume()}>
          {saved => <Action id="article-resume" onClick={() => select(saved().index, saved().page)}>
            Continue reading
          </Action>}
        </Show>
      </row>
      <Show when={sources() && feed()}>
        <column id="reader-feed" width="full" minWidth={0} gap={8} padding={10} radius={12} background={theme().group}>
          <label id="reader-feed-source" width="full" fontWeight="bold" color={theme().ink}>
            {feed()?.source === "override" ? "Session feed" : feed()?.source === "local" ? "Local feed" : "Welcome feed"}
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
              Reader will ask you to choose one file at a time. The update keeps your data and turns off sharing with Board.
              To share again, allow Reader in Apps.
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
          <Show when={feed()?.status}>
            <label id="reader-feed-status" width="full" color={theme().ink}>{feed()?.status}</label>
          </Show>
        </column>
      </Show>
      <Show when={article()} fallback={
        <label id="reader-empty" color={theme().muted}>The local feed contains no readable articles.</label>
      }>
        <row id="reading-desk" minWidth={0} width="full" gap={12} flexWrap={true} align="start">
          <Show when={state().articles.length > 1}>
            <column minWidth={236} width={260} flexGrow={1} flexShrink={1} radius={12}
              padding={8} gap={10} background={theme().group}>
              <row flexWrap={true} align="center" justify="between" gap={6}>
                <Action id="article-prev" compact onClick={() => move(-1)}>Previous</Action>
                <column align="center" gap={4}>
                  <label color={theme().muted} fontSize={13}>{index() + 1 + " / " + state().articles.length}</label>
                  <panel width={32} height={2} radius={1} background={theme().line} align="start">
                    <Animated id="reader-progress" prop="width" height={2} radius={1} background={theme().ink}
                      width={32 * fraction()} value={32 * fraction()} duration={180} easing="ease_out" />
                  </panel>
                </column>
                <Action id="article-next" compact onClick={() => move(1)}>Next</Action>
                <Action id="article-titles" compact quiet onClick={() => setTitles(!titles())}>
                  {titles() ? "Close" : "Titles"}
                </Action>
              </row>
              <Show when={titles()}>
                <WorkList id="article" items={state().articles} selected={article()}
                  title={(entry: Article) => entry.title} placeholder="Search article titles"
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
              <label id="collect-blocked" width="full" color={theme().warn}>Article sharing is off. Review access in Apps.</label>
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
              </Show>
            </row>
            <label id="article-body" width="full" fontSize={size()} color={theme().ink}>{pages()[page()] || ""}</label>
          </column>
        </row>
      </Show>
    </column>
  );
});
