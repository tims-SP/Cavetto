// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, Show } from "solid-js";
import { start, Heading, Action } from "./app.tsx";
import { createCursor, createImportCursor, createRemoval, receiptText } from "./media-selection.ts";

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
  bookmarks?: number[];
}

interface BookState {
  shelf: BookSummary[];
  available?: string[];
  current?: BookCurrent | null;
  excerpts?: Array<{ index: number; title: string; chapter: string; passage: number; text: string; revision?: string }>;
  status?: string;
  receipt?: Record<string, unknown> | null;
}

start<BookState>({ shelf: [], available: [], current: null, excerpts: [] }, (state, request) => {
  const files = createImportCursor(() => state().available, () => state().shelf);
  const shelf = createCursor(() => state().shelf, book => book.id, () => state().current?.id);
  const book = shelf.item;
  const removal = createRemoval(book, id => request("books_remove", { id }));
  const excerpts = () => state().excerpts ?? [];
  const notes = createCursor(excerpts, note => String(note.index),
    () => String(excerpts().at(-1)?.index));
  const bookmarks = createMemo(() => {
    const current = state().current;
    const marks = current?.bookmarks ?? [];
    const here = current?.position ?? 0;
    return {
      previous: marks.findLast(mark => mark < here),
      next: marks.find(mark => mark > here),
    };
  });
  function excerptPosition() {
    const current = state().current;
    const note = notes.item();
    if (!current || !note?.revision?.startsWith(current.id)) return;
    const position = note.passage - 1;
    if (position >= 0 && position < current.passages && position !== current.position) return position;
  }
  function jump(position: number | undefined) {
    const current = state().current;
    if (!current || position === undefined || position < 0 || position >= current.passages) return;
    removal.cancel();
    request("books_page", { delta: position - current.position });
  }
  function importBook() {
    const path = files.item();
    if (!path) return;
    removal.cancel();
    shelf.follow();
    request("books_import", { path });
  }
  function move(step: -1 | 1) {
    removal.cancel();
    shelf.move(step);
  }
  function saveExcerpt() {
    const current = state().current;
    if (!current) return;
    // The host deduplicates a quotation by source revision and passage.
    // Saving one again selects its existing entry, even after newer notes.
    const existing = excerpts().find(note =>
      note.revision?.startsWith(current.id) && note.passage === current.position + 1);
    if (existing) notes.pin(existing);
    else notes.follow();
    request("books_excerpt");
  }
  function exportExcerpt() {
    const note = notes.item();
    if (note) request("books_export", { index: note.index });
  }
  return (
    <column id="books" gap={8} minWidth={0}>
      <Heading>E-book reader</Heading>
      <label id="book-candidate" color="#5C6F6B">{files.item() ??
        (state().available?.length ? "All available books imported." : "Place a book in the library to import.")}</label>
      <row flexWrap={true} gap={8}>
        <Show when={files.item()}>
          <Action id="book-import" primary onClick={importBook}>Import book</Action>
        </Show>
        <Show when={files.count() > 1}>
          <Action id="book-file-prev" onClick={() => files.move(-1)}>Previous file</Action>
          <Action id="book-file-next" onClick={() => files.move(1)}>Next file</Action>
        </Show>
      </row>
      <label id="book-count" color="#46655F">{"Books · " + shelf.count()}</label>
      <Show when={book()}>
        <label id="book-selection" color="#163F36">{"On shelf · " + book()?.name}</label>
        <row flexWrap={true} gap={8}>
          <Show when={shelf.count() > 1}>
            <Action id="book-prev" onClick={() => move(-1)}>Previous book</Action>
            <Action id="book-next" onClick={() => move(1)}>Next book</Action>
          </Show>
          <Show when={book()?.id !== state().current?.id}>
            <Action id="book-select" primary onClick={() => request("books_select", { id: book()?.id })}>Open book</Action>
          </Show>
          <Show when={!removal.pending()}>
            <Action id="book-remove" onClick={removal.ask}>Remove from shelf</Action>
          </Show>
        </row>
        <Show when={removal.pending()}>
          <label color="#784133">{"Remove " + book()?.name + " and its bookmarks? Saved excerpts and the original in Home stay."}</label>
          <row flexWrap={true} gap={8}>
            <Action id="book-remove-cancel" onClick={removal.cancel}>Cancel</Action>
            <Action id="book-remove-confirm" onClick={removal.confirm}>Confirm removal</Action>
          </row>
        </Show>
      </Show>
      <Show when={state().current} fallback={<label color="#536B66">Open a book to start reading.</label>}>
        <label id="book-title" fontSize={18} color="#163F36">{state().current?.title}</label>
        <Show when={state().current?.author}>
          <label id="book-author" color="#46655F">{state().current?.author}</label>
        </Show>
        <label id="book-chapter" color="#46655F">{(state().current?.chapter || "") + " · " +
          ((state().current?.position ?? 0) + 1) + " / " + (state().current?.passages ?? 0)}</label>
        <label id="book-passage" color="#273E39">{state().current?.text || ""}</label>
        <row flexWrap={true} gap={8}>
          <Show when={(state().current?.position ?? 0) > 0}>
            <Action id="book-page-prev" onClick={() => request("books_page", { delta: -1 })}>Previous page</Action>
          </Show>
          <Show when={(state().current?.position ?? 0) + 1 < (state().current?.passages ?? 0)}>
            <Action id="book-page-next" onClick={() => request("books_page", { delta: 1 })}>Next page</Action>
          </Show>
          <Action id="book-bookmark" onClick={() => request("books_bookmark")}>
            {state().current?.bookmarked ? "Remove bookmark" : "Bookmark"}
          </Action>
          <Show when={bookmarks().previous !== undefined}>
            <Action id="book-bookmark-prev" onClick={() => jump(bookmarks().previous)}>Previous bookmark</Action>
          </Show>
          <Show when={bookmarks().next !== undefined}>
            <Action id="book-bookmark-next" onClick={() => jump(bookmarks().next)}>Next bookmark</Action>
          </Show>
          <Action id="book-excerpt" primary onClick={saveExcerpt}>Save excerpt</Action>
        </row>
      </Show>
      <label id="book-excerpts" color="#46655F">{"Excerpts · " + notes.count()}</label>
      <Show when={notes.item()}>
        <label id="book-excerpt-location" color="#163F36">
          {notes.item()?.title + " · " + notes.item()?.chapter + " · " + notes.item()?.passage}
        </label>
        <label id="book-excerpt-text" color="#273E39">{notes.item()?.text}</label>
        <row flexWrap={true} gap={8}>
          <Show when={notes.count() > 1}>
            <Action id="book-excerpt-prev" onClick={() => notes.move(-1)}>Previous excerpt</Action>
            <Action id="book-excerpt-next" onClick={() => notes.move(1)}>Next excerpt</Action>
          </Show>
          <Show when={excerptPosition() !== undefined}>
            <Action id="book-excerpt-return" onClick={() => jump(excerptPosition())}>Go to passage</Action>
          </Show>
          <Action id="book-export" onClick={exportExcerpt}>Export excerpt</Action>
        </row>
      </Show>
      <label id="book-status" color="#30564F">{state().status || "Ready"}</label>
      <Show when={state().receipt}>
        <label id="book-receipt" value={JSON.stringify(state().receipt)} color="#145E52">{receiptText(state().receipt)}</label>
      </Show>
    </column>
  );
});
