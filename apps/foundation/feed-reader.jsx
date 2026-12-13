import { start, Heading, Action } from "./app.jsx";
import { createSignal } from "solid-js";

start({articles: []}, (state, request) => {
  const [index, setIndex] = createSignal(0);
  const [page, setPage] = createSignal(0);
  const article = () => state().articles[index()];
  const pages = () => article()?.pages || [""];
  const move = delta => {
    const n = state().articles.length;
    if (n) { setIndex((index() + delta + n) % n); setPage(0); }
  };
  return (
    <column id="reader" gap={10} minWidth={0}>
      <Heading>Feed reader</Heading>
      <row flexWrap={true} align="center" gap={8}>
        <Action id="article-prev" onClick={() => move(-1)}>Previous</Action>
        <label color="#46655F">{`${index()+1} / ${state().articles.length}`}</label>
        <Action id="article-next" onClick={() => move(1)}>Next</Action>
      </row>
      <label id="article-title" fontSize={22} fontWeight="bold" color="#173C35">{article()?.title || ""}</label>
      <label id="article-body" width="full" fontSize={15} color="#273E39">{pages()[page()]}</label>
      <row flexWrap={true} align="center" gap={8}>
        <Action id="article-page" onClick={() => setPage((page()+1) % pages().length)}>
          {`Page ${page()+1} / ${pages().length}`}
        </Action>
        <Action id="collect" primary onClick={() => request("collect", {id: article().id})}>Add to board</Action>
      </row>
    </column>
  );
});
