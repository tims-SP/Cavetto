// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, Show } from "solid-js";
import { start, Heading, Action, theme } from "./app.tsx";
import { ReadingSize, WorkList } from "./work-list.tsx";
import { MediaFeedback, MediaImport, RemoveItem } from "./media-workspace.tsx";
import { createCursor, createImportCursor, createRemoval } from "./media-selection.ts";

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
  recentImport?: string;
  current?: BookCurrent | null;
  excerpts?: Array<{ index: number; title: string; chapter: string; passage: number; text: string; revision?: string }>;
  status?: string;
  receipt?: Record<string, unknown> | null;
}

start<BookState>({ shelf: [], available: [], current: null, excerpts: [] }, (state, request) => {
  const [size, setSize] = createSignal(18);
  const files = createImportCursor(() => state().available, () => state().shelf, () => state().recentImport);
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
  function choose(entry: BookSummary) {
    removal.cancel();
    shelf.pin(entry);
  }
  return (
    <column id="books" gap={15} width="full" minWidth={0} flexShrink={0}>
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>E-book reader</Heading>
        <label id="book-count" color={theme().muted} fontSize={14}>{"Books · " + shelf.count()}</label>
      </row>
      <MediaImport id="book" candidates={files} available={!!state().available?.length} onImport={importBook} />
      <panel height={1} width="full" background={theme().line} />
      <row id="book-desk" gap={18} align="start" minWidth={0} flexWrap={true}>
        <Show when={book()}>
          <column width={258} flexGrow={1} flexShrink={1} minWidth={214} gap={12}
            padding={12} radius={12} background={theme().group}>
            <Heading level={3}>Bookshelf</Heading>
            <Show when={shelf.count() > 1}>
              <WorkList id="book" items={state().shelf} selected={book()}
                title={(entry: BookSummary) => entry.title || entry.name}
                keywords={(entry: BookSummary) => [entry.author, entry.name].filter(part => part)}
                placeholder="Title, author or filename" onPick={choose} />
              <row flexWrap={true} gap={6}>
                <Action id="book-prev" compact onClick={() => move(-1)}>Previous book</Action>
                <Action id="book-next" compact onClick={() => move(1)}>Next book</Action>
              </row>
            </Show>
            <label id="book-selection" fontSize={14} color={theme().muted}>{"On shelf · " + book()?.name}</label>
            <Show when={book()?.id !== state().current?.id}>
              <label fontWeight="semibold" color={theme().ink}>{book()?.title}</label>
              <Show when={book()?.author}>
                <label color={theme().muted} fontSize={14}>{book()?.author}</label>
              </Show>
              <Action id="book-select" primary onClick={() => request("books_select", { id: book()?.id })}>Open book</Action>
            </Show>
            <RemoveItem id="book" removal={removal} label="Remove from shelf"
              warning={"Remove " + book()?.name + " and its bookmarks? Saved excerpts and the original in Home stay."} />
          </column>
        </Show>
        <column width={390} flexGrow={4} flexShrink={1} minWidth={236} gap={16} padding={6}>
          <Show when={state().current} fallback={
            <label id="book-empty" color={theme().muted}>Open a book to start reading.</label>
          }>
            <row align="center" justify="between" gap={8} flexWrap={true}>
              <ReadingSize id="book" size={size()} onChange={setSize} />
              <Action id="book-bookmark" onClick={() => request("books_bookmark")}>
                {state().current?.bookmarked ? "Remove bookmark" : "Bookmark"}
              </Action>
            </row>
            <column gap={6} minWidth={0}>
              <label id="book-title" fontSize={26} fontWeight="bold" color={theme().ink}>{state().current?.title}</label>
              <Show when={state().current?.author}>
                <label id="book-author" color={theme().muted}>{state().current?.author}</label>
              </Show>
              <label id="book-chapter" color={theme().muted} fontSize={14}>
                {(state().current?.chapter || "Passage") + " · " +
                  ((state().current?.position ?? 0) + 1) + " / " + (state().current?.passages ?? 0)}
              </label>
            </column>
            <label id="book-passage" width="full" fontSize={size()} color={theme().ink}>{state().current?.text || ""}</label>
            <row flexWrap={true} gap={8}>
              <Show when={(state().current?.position ?? 0) > 0}>
                <Action id="book-page-prev" onClick={() => request("books_page", { delta: -1 })}>Previous page</Action>
              </Show>
              <Show when={(state().current?.position ?? 0) + 1 < (state().current?.passages ?? 0)}>
                <Action id="book-page-next" onClick={() => request("books_page", { delta: 1 })}>Next page</Action>
              </Show>
              <Action id="book-excerpt" primary onClick={saveExcerpt}>Save excerpt</Action>
            </row>
            <Show when={bookmarks().previous !== undefined || bookmarks().next !== undefined}>
              <row flexWrap={true} gap={8}>
                <Show when={bookmarks().previous !== undefined}>
                  <Action id="book-bookmark-prev" compact quiet onClick={() => jump(bookmarks().previous)}>Previous bookmark</Action>
                </Show>
                <Show when={bookmarks().next !== undefined}>
                  <Action id="book-bookmark-next" compact quiet onClick={() => jump(bookmarks().next)}>Next bookmark</Action>
                </Show>
              </row>
            </Show>
          </Show>
          <panel height={1} width="full" background={theme().line} />
          <label id="book-excerpts" fontSize={16} fontWeight="semibold" color={theme().ink}>
            {"Excerpts · " + notes.count()}
          </label>
          <Show when={notes.count() > 1}>
            <WorkList id="excerpt" items={excerpts()} selected={notes.item()}
              title={(note) => note.title + " · " + note.passage}
              keywords={(note) => [note.chapter, note.text]}
              placeholder="Search excerpts" onPick={note => notes.pin(note)} />
          </Show>
          <Show when={notes.item()}>
            <column minWidth={0} padding={14} gap={9} radius={10} background={theme().group}>
              <label id="book-excerpt-location" color={theme().muted} fontSize={13}>
                {notes.item()?.title + " · " + notes.item()?.chapter + " · " + notes.item()?.passage}
              </label>
              <label id="book-excerpt-text" width="full" color={theme().ink}>{notes.item()?.text}</label>
              <row flexWrap={true} gap={6}>
                <Show when={notes.count() > 1}>
                  <Action id="book-excerpt-prev" compact onClick={() => notes.move(-1)}>Previous excerpt</Action>
                  <Action id="book-excerpt-next" compact onClick={() => notes.move(1)}>Next excerpt</Action>
                </Show>
                <Show when={excerptPosition() !== undefined}>
                  <Action id="book-excerpt-return" compact onClick={() => jump(excerptPosition())}>Go to passage</Action>
                </Show>
                <Action id="book-export" compact onClick={exportExcerpt}>Export excerpt</Action>
              </row>
            </column>
          </Show>
        </column>
      </row>
      <MediaFeedback id="book" status={state().status} receipt={state().receipt} />
    </column>
  );
});
