// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import { start, Heading, Action } from "./app.tsx";
import { Animated } from "../../packages/ui-kit/solid/motion.jsx";
import { Show, createSignal } from "solid-js";

interface Article {
  id: string;
  title: string;
  pages?: string[];
}

interface FeedState {
  articles: Article[];
  trackProgress?: boolean;
  progress?: { id: string; page: number } | null;
}

start<FeedState>({ articles: [] }, (state, request) => {
  const [cursor, setCursor] = createSignal<{ index: number; page: number }>();
  const index = () => cursor()?.index ?? 0;
  const page = () => cursor()?.page ?? 0;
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
    if (!entry) return;
    setCursor({ index: target, page: nextPage });
    if (state().trackProgress) request("read_progress", { id: entry.id, page: nextPage });
  };
  const move = (delta: number) => {
    const n = state().articles.length;
    if (n > 1) select((index() + delta + n) % n, 0);
  };
  const turn = (delta: number) => {
    const n = pages().length;
    if (n > 1) select(index(), (page() + delta + n) % n);
  };
  const fraction = () => state().articles.length ? (index() + 1) / state().articles.length : 0;
  return (
    <column id="reader" gap={10} minWidth={0}>
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>Feed reader</Heading>
        <Show when={resume()}>
          {saved => <Action id="article-resume" onClick={() => select(saved().index, saved().page)}>
            Continue reading
          </Action>}
        </Show>
      </row>
      <Show when={state().articles.length > 1}>
        <row flexWrap={true} align="center" gap={8}>
          <Action id="article-prev" onClick={() => move(-1)}>Previous</Action>
          <column align="center" width={52} gap={2}>
            <label color="#46655F">{`${index() + 1} / ${state().articles.length}`}</label>
            <Animated id="reader-progress" prop="width" height={2} radius={1} background="#278476"
              width={32 * fraction()} value={32 * fraction()} duration={180} easing="ease_out" />
          </column>
          <Action id="article-next" onClick={() => move(1)}>Next</Action>
        </row>
      </Show>
      <label id="article-title" fontSize={22} fontWeight="bold" color="#173C35">{article()?.title || ""}</label>
      <label id="article-body" width="full" fontSize={15} color="#273E39">{pages()[page()] || ""}</label>
      <row flexWrap={true} align="center" gap={8}>
        <Show when={pages().length > 1} fallback={<label id="article-page" color="#46655F">Page 1 / 1</label>}>
          <Action id="article-page-prev" onClick={() => turn(-1)}>Back a page</Action>
          <Action id="article-page" onClick={() => turn(1)}>
            {`Next page · ${page() + 1} / ${pages().length}`}
          </Action>
        </Show>
        <Action id="collect" primary onClick={() => request("collect", { id: article()?.id })}>Add to board</Action>
      </row>
    </column>
  );
});
