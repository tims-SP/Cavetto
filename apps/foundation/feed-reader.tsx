// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { start, Heading, Action } from "./app.tsx";
import { Animated } from "../../packages/ui-kit/solid/motion.jsx";
import { createSignal } from "solid-js";

interface Article {
  id: string;
  title: string;
  pages?: string[];
}

interface FeedState {
  articles: Article[];
}

start<FeedState>({ articles: [] }, (state, request) => {
  const [index, setIndex] = createSignal(0);
  const [page, setPage] = createSignal(0);
  const article = () => state().articles[index()];
  const pages = () => article()?.pages || [""];
  const move = (delta: number) => {
    const n = state().articles.length;
    if (n) { setIndex((index() + delta + n) % n); setPage(0); }
  };
  return (
    <column id="reader" gap={10} minWidth={0}>
      <Heading>Feed reader</Heading>
      <row flexWrap={true} align="center" gap={8}>
        <Action id="article-prev" onClick={() => move(-1)}>Previous</Action>
        <column align="center" width={42} gap={2}>
          <label color="#46655F">{`${index()+1} / ${state().articles.length}`}</label>
          <Animated id="reader-progress" prop="width" height={2} radius={1} background="#278476"
            width={32 * (index()+1) / Math.max(1, state().articles.length)}
            value={32 * (index()+1) / Math.max(1, state().articles.length)} duration={180} easing="ease_out" />
        </column>
        <Action id="article-next" onClick={() => move(1)}>Next</Action>
      </row>
      <label id="article-title" fontSize={22} fontWeight="bold" color="#173C35">{article()?.title || ""}</label>
      <label id="article-body" width="full" fontSize={15} color="#273E39">{pages()[page()] || ""}</label>
      <row flexWrap={true} align="center" gap={8}>
        <Action id="article-page" onClick={() => setPage((page()+1) % pages().length)}>
          {`Page ${page()+1} / ${pages().length}`}
        </Action>
        <Action id="collect" primary onClick={() => request("collect", { id: article()?.id })}>Add to board</Action>
      </row>
    </column>
  );
});
