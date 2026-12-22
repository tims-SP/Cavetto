// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, Show } from "solid-js";
import { start, Heading, Action, theme } from "./app.tsx";
import { ReadingSize, WorkList } from "./work-list.tsx";
import { MediaFeedback, MediaImport, RemoveItem } from "./media-workspace.tsx";
import { createCursor, createImportCursor, createRemoval } from "./media-selection.ts";

const MAX_EXCERPTS = 500;

interface BookSummary {
  revision?: string;
  id: string;
  name: string;
  title: string;
  author: string;
  passages: number;
}

interface BookCurrent {
  id: string;
  revision: string;
  title: string;
  author: string;
  chapter: string;
  position: number;
  passages: number;
  text: string;
  bookmarks?: number[];
}

interface BookState {
  recovery?: { available: boolean; error: string };
  shelf: BookSummary[];
  available?: string[];
  recentImport?: string;
  current?: BookCurrent | null;
  excerpts?: Array<{ index: number; title: string; chapter: string; passage: number; text: string; revision?: string; matchesCurrent?: boolean | null }>;
  status?: string;
  receipt?: Record<string, unknown> | null;
}

start<BookState>({ shelf: [], available: [], current: null, excerpts: [] }, (state, request) => {
  const [size, setSize] = createSignal(18);
  const files = createImportCursor(() => state().available, () => state().shelf, () => state().recentImport);
  const shelf = createCursor(() => state().shelf, book => book.id, () => state().current?.id);
  // A missing imported copy leaves no current ID in the host payload.
  // Never offer to open or remove the first of several books by default.
  const needsChoice = createMemo(() => !state().current && shelf.count() > 1);
  const recovery = createMemo(() => {
    if (!needsChoice()) return;
    const [picked, pick] = createSignal<string>();
    return { picked, pick };
  });
  function book() {
    const choice = recovery();
    const item = shelf.item();
    return !choice || choice.picked() === item?.id ? item : undefined;
  }
  // A missing reading copy can return with the same shelf ID. Retire
  // the prompt on loss of the open book, but keep it on ordinary refresh.
  const candidate = createMemo(files.item);
  const readingId = createMemo(() => state().current?.id);
  const removal = createMemo(() => {
    const path = candidate();
    const current = readingId();
    return createRemoval(() => candidate() === path && readingId() === current ? book() : undefined,
      id => request("books_remove", { id }));
  });
  const excerpts = () => state().excerpts ?? [];
  // Both hosts append new excerpts. Follow the newest only after the host
  // confirms the addition, preserving the export selection on a failed write.
  const excerptCount = createMemo(() => excerpts().length);
  const notes = createMemo(() => {
    const last = excerptCount() - 1;
    return createCursor(excerpts, note => String(note.index), () => String(excerpts()[last]?.index));
  });
  // A delayed pointer event must stay tied to the reading position or quotation that created it.
  const pageKey = () => {
    const page = state().current;
    return page && JSON.stringify([page.id, page.revision, page.position, page.text]);
  };
  const noteKey = () => {
    const note = notes().item();
    return note && JSON.stringify([note.index, note.revision, note.passage, note.text]);
  };
  const bookmarks = createMemo(() => {
    const current = state().current;
    const marks = current?.bookmarks ?? [];
    const here = current?.position ?? 0;
    return {
      marked: marks.includes(here),
      previous: marks.findLast(mark => mark < here),
      next: marks.find(mark => mark > here),
    };
  });
  function toggleBookmark() {
    const current = state().current;
    if (!current) return;
    removal().cancel();
    const { id, position, bookmarks: marks = [] } = current;
    // Send the desired state. A retry before acknowledgement must not invert it.
    const next = bookmarks().marked
      ? marks.filter(mark => mark !== position)
      : [...marks, position].sort((a, b) => a - b);
    request("books_bookmark", { id, position, bookmarks: next });
  }
  // Both providers identify shelf entries by the first 16 hex digits of the source revision.
  const excerptSource = createMemo(() => {
    const note = notes().item();
    if (!note?.revision || !/^[0-9a-f]{64}$/.test(note.revision) || !Number.isSafeInteger(note.passage)) return;
    const id = note.revision.slice(0, 16);
    const matches = state().shelf.filter(entry => entry.id === id);
    const source = matches[0];
    if (matches.length !== 1 || !source || !Number.isSafeInteger(source.passages)
      || (source.revision && source.revision !== note.revision) || note.matchesCurrent === false
      || (source.id === state().current?.id && state().current?.revision && state().current?.revision !== note.revision)
      || note.passage < 1 || note.passage > source.passages) return;
    return source;
  });
  // Opening a highlighted book changes the reading context without moving
  // the shelf cursor. Retire its removal prompt even if opening fails.
  function openBook(source: BookSummary | undefined) {
    if (!source || source.id === state().current?.id) return;
    choose(source);
    // Open the saved checkpoint first. Only the returned Host state can
    // tell us the correct delta for a subsequent Go to passage action.
    request("books_select", { id: source.id });
  }
  function excerptPosition() {
    const current = state().current;
    const note = notes().item();
    if (!current || !note || excerptSource()?.id !== current.id) return;
    const position = note.passage - 1;
    if (position >= 0 && position < current.passages && position !== current.position) return position;
  }
  function jump(position: number | undefined) {
    const current = state().current;
    if (!current || position === undefined || position < 0 || position >= current.passages) return;
    removal().cancel();
    request("books_page", { delta: position - current.position });
  }
  function turnPage(step: -1 | 1) {
    const current = state().current;
    if (current) jump(current.position + step);
  }
  function changeSize(value: number) {
    removal().cancel();
    setSize(value);
  }
  function importBook() {
    const path = files.item();
    if (!path) return;
    removal().cancel();
    shelf.follow();
    request("books_import", { path });
  }
  function move(step: -1 | 1) {
    removal().cancel();
    const item = shelf.move(step);
    if (item) recovery()?.pick(item.id);
  }
  const savedExcerpt = createMemo(() => {
    const current = state().current;
    if (!current?.revision) return;
    return excerpts().find(note =>
      note.revision === current.revision && note.passage === current.position + 1 && note.matchesCurrent !== false);
  });
  const excerptFull = () => excerptCount() >= MAX_EXCERPTS && !savedExcerpt();
  function saveExcerpt() {
    const current = state().current;
    if (!current?.revision || excerptFull()) return;
    removal().cancel();
    const existing = savedExcerpt();
    if (existing) {
      notes().pin(existing);
      return;
    }
    // Append only against the confirmed library snapshot. A replay with
    // the same index cannot create another copy.
    request("books_excerpt", { revision: current.revision, position: current.position, index: excerptCount() });
  }
  function exportExcerpt() {
    const note = notes().item();
    if (note) request("books_export", { index: note.index });
  }
  function choose(entry: BookSummary) {
    removal().cancel();
    shelf.pin(entry);
    recovery()?.pick(entry.id);
  }
  const desk = () => (
    <column id="books" gap={15} width="full" minWidth={0} flexShrink={0}>
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>E-book reader</Heading>
        <label id="book-count" color={theme().muted} fontSize={14}>{"Books · " + shelf.count()}</label>
      </row>
      <MediaImport id="book" candidates={files} available={!!state().available?.length} onImport={importBook} />
      <panel height={1} width="full" background={theme().line} />
      <row id="book-desk" gap={18} align="start" minWidth={0} flexWrap={true}>
        <Show when={shelf.count() > 0}>
          <column width={258} flexGrow={1} flexShrink={1} minWidth={214} gap={12}
            padding={12} radius={12} background={theme().group}>
            <Heading level={3}>Bookshelf</Heading>
            <Show when={shelf.count() > 1}>
              <WorkList id="book" items={state().shelf} selected={book()}
                title={(entry: BookSummary) => entry.title || entry.name}
                keywords={(entry: BookSummary) => [entry.author, entry.name].filter(part => part)}
                placeholder="Title, author or filename" onPick={choose} />
            </Show>
            <Show when={book()}>
              <Show when={shelf.count() > 1}>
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
                <Action id="book-select" primary onClick={() => openBook(book())}>Open book</Action>
              </Show>
              <RemoveItem id="book" removal={removal()} label="Remove from shelf"
                warning={"Remove " + book()?.name + " and its bookmarks? Saved excerpts and the original in Home stay."} />
            </Show>
          </column>
        </Show>
        <column width={390} flexGrow={4} flexShrink={1} minWidth={236} gap={16} padding={6}>
          <Show when={pageKey()} keyed fallback={
            <label id="book-empty" color={theme().muted}>
              {shelf.count() ? "Choose a book on the shelf and select Open book. Keep the entry to retain progress and bookmarks."
                : "Open a book to start reading."}
            </label>
          }>
            {_page => (
              <column width="full" minWidth={0} gap={16}>
                <row align="center" justify="between" gap={8} flexWrap={true}>
                  <ReadingSize id="book" size={size()} onChange={changeSize} />
                  <Action id="book-bookmark" onClick={toggleBookmark}>
                    {bookmarks().marked ? "Remove bookmark" : "Bookmark"}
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
                    <Action id="book-page-prev" onClick={() => turnPage(-1)}>Previous page</Action>
                  </Show>
                  <Show when={(state().current?.position ?? 0) + 1 < (state().current?.passages ?? 0)}>
                    <Action id="book-page-next" onClick={() => turnPage(1)}>Next page</Action>
                  </Show>
                  <Action id="book-excerpt" primary disabled={excerptFull()} onClick={saveExcerpt}>
                    {excerptFull() ? "Excerpt limit reached" : "Save excerpt"}
                  </Action>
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
              </column>
            )}
          </Show>
          <panel height={1} width="full" background={theme().line} />
          <label id="book-excerpts" fontSize={16} fontWeight="semibold" color={theme().ink}>
            {"Excerpts · " + excerptCount()}
          </label>
          <Show when={excerptCount() > 1}>
            <WorkList id="excerpt" items={excerpts()} selected={notes().item()}
              title={(note) => note.title + " · " + note.passage}
              keywords={(note) => [note.chapter, note.text]}
              placeholder="Search excerpts" onPick={note => notes().pin(note)} />
          </Show>
          <Show when={noteKey()} keyed>
            {_note => (
              <column minWidth={0} padding={14} gap={9} radius={10} background={theme().group}>
                <label id="book-excerpt-location" color={theme().muted} fontSize={13}>
                  {notes().item()?.title + " · " + notes().item()?.chapter + " · " + notes().item()?.passage}
                </label>
                <Show when={notes().item()?.revision && !excerptSource()}>
                  <label id="book-excerpt-missing" fontSize={13} color={theme().muted}>
                    Source unavailable. You can still export this excerpt.
                  </label>
                </Show>
                <label id="book-excerpt-text" width="full" color={theme().ink}>{notes().item()?.text}</label>
                <row flexWrap={true} gap={6}>
                  <Show when={excerptCount() > 1}>
                    <Action id="book-excerpt-prev" compact onClick={() => notes().move(-1)}>Previous excerpt</Action>
                    <Action id="book-excerpt-next" compact onClick={() => notes().move(1)}>Next excerpt</Action>
                  </Show>
                  <Show when={excerptSource() && excerptSource()?.id !== state().current?.id}>
                    <Action id="book-excerpt-open" compact onClick={() => openBook(excerptSource())}>Open source book</Action>
                  </Show>
                  <Show when={excerptPosition() !== undefined}>
                    <Action id="book-excerpt-return" compact onClick={() => jump(excerptPosition())}>Go to passage</Action>
                  </Show>
                  <Action id="book-export" compact onClick={exportExcerpt}>Export excerpt</Action>
                </row>
              </column>
            )}
          </Show>
        </column>
      </row>
      <MediaFeedback id="book" status={state().status} receipt={state().receipt} />
    </column>
  );
  return (
    <Show when={state().recovery} fallback={desk()}>
      {recovery => (
        <column id="books-recovery" gap={15} width="full" minWidth={0}>
          <Heading>Books needs attention</Heading>
          <label id="book-recovery-status" width="full" color={theme().ink}>
            {recovery().error || (recovery().available
              ? "Restore the last verified copy? Newer changes may be lost. The damaged index will be kept."
              : "No verified copy available. Your library is unchanged. Retry Books to check again.")}
          </label>
          <Show when={recovery().available}>
            <Action id="book-restore" primary onClick={() => request("books_restore")}>Restore previous version</Action>
          </Show>
        </column>
      )}
    </Show>
  );
});
