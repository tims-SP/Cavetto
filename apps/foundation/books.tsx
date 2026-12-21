// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { start, Heading, Action } from "./app.tsx";
import { Show, createSignal } from "solid-js";

interface BookSummary {
  id: string;
  name: string;
  title: string;
  author: string;
  passages: number;
}

interface BookCurrent {
  id: string;
  title: string;
  author: string;
  chapter: string;
  position: number;
  passages: number;
  text: string;
  bookmarked: boolean;
}

interface BookState {
  shelf: BookSummary[];
  available?: string[];
  current?: BookCurrent | null;
  excerpts?: Array<{ index: number; title: string; chapter: string; passage: number; text: string }>;
  status?: string;
  receipt?: Record<string, unknown> | null;
}

start<BookState>({ shelf: [], available: [], current: null, excerpts: [] }, (state, request) => {
  const [pos, setPos] = createSignal(0);
  const count = () => state().shelf.length;
  const book = () => count() ? state().shelf[pos() % count()] : undefined;
  const move = (delta: number) => count() && setPos((pos() + delta + count()) % count());
  const nextImport = () => (state().available || [])[0] || "";
  return (
    <column id="books" gap={8} minWidth={0}>
      <Heading>E-book reader</Heading>
      <label id="book-count" color="#46655F">{`Books · ${count()}`}</label>
      <label id="book-candidate" color="#5C6F6B">{nextImport() || "Place a book in the library to import."}</label>
      <row flexWrap={true} gap={8}>
        <Action id="book-import" onClick={() => request("books_import", { path: nextImport() })}>Import</Action>
        <Action id="book-prev" onClick={() => move(-1)}>Previous book</Action>
        <Action id="book-next" onClick={() => move(1)}>Next book</Action>
        <Action id="book-select" onClick={() => request("books_select", { id: book()?.id })}>Open</Action>
      </row>
      <Show when={state().current} fallback={<label color="#536B66">Open a book to start reading.</label>}>
        <label id="book-title" fontSize={20} color="#163F36">{state().current?.title}</label>
        <label id="book-chapter" color="#46655F">{`${state().current?.chapter || ""} · ${(state().current?.position ?? 0) + 1} / ${state().current?.passages ?? 0}`}</label>
        <label id="book-passage" color="#273E39">{state().current?.text || ""}</label>
        <row flexWrap={true} gap={8}>
          <Action id="book-page-prev" onClick={() => request("books_page", { delta: -1 })}>Previous page</Action>
          <Action id="book-page-next" onClick={() => request("books_page", { delta: 1 })}>Next page</Action>
          <Action id="book-bookmark" onClick={() => request("books_bookmark")}>
            {state().current?.bookmarked ? "Remove bookmark" : "Bookmark"}
          </Action>
          <Action id="book-excerpt" primary onClick={() => request("books_excerpt")}>Save excerpt</Action>
          <Action id="book-export" onClick={() => request("books_export", { index: 0 })}>Export excerpt</Action>
        </row>
      </Show>
      <Show when={book()}>
        <Action id="book-remove" onClick={() => request("books_remove", { id: book()?.id })}>Remove book</Action>
      </Show>
      <label id="book-excerpts" color="#46655F">{`Excerpts · ${(state().excerpts || []).length}`}</label>
      <label id="book-receipt" value={JSON.stringify(state().receipt)} color="#145E52">
        {state().receipt ? JSON.stringify(state().receipt) : ""}
      </label>
      <label id="book-status" color="#30564F">{state().status || "Ready"}</label>
    </column>
  );
});
