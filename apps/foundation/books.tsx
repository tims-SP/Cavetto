// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, Show } from "solid-js";
import { start, Heading, Action, theme } from "./app.tsx";
import { ReadingSize, WorkList } from "./work-list.tsx";
import { MediaFeedback, MediaImport, RemoveItem } from "./media-workspace.tsx";
import { createCursor, createImportCursor, createRemoval } from "./media-selection.ts";
import { registerMessages, t } from "./i18n.ts";

const MAX_EXCERPTS = 500;

interface BookSummary {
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
  // A change of import candidate ends the current shelf confirmation. Keep
  // the prompt on an ordinary host refresh that still selects the same path.
  const candidate = createMemo(files.item);
  const removal = createMemo(() => {
    const path = candidate();
    return createRemoval(() => candidate() === path ? book() : undefined,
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
      || note.passage < 1 || note.passage > source.passages) return;
    return source;
  });
  function openSource() {
    const source = excerptSource();
    if (!source || source.id === state().current?.id) return;
    removal().cancel();
    shelf.pin(source);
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
  function importBook() {
    const path = files.item();
    if (!path) return;
    removal().cancel();
    shelf.follow();
    request("books_import", { path });
  }
  function move(step: -1 | 1) {
    removal().cancel();
    shelf.move(step);
  }
  const savedExcerpt = createMemo(() => {
    const current = state().current;
    if (!current?.revision) return;
    return excerpts().find(note =>
      note.revision === current.revision && note.passage === current.position + 1);
  });
  const excerptFull = () => excerptCount() >= MAX_EXCERPTS && !savedExcerpt();
  function saveExcerpt() {
    const current = state().current;
    if (!current?.revision || excerptFull()) return;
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
  }
  return (
    <column id="books" gap={15} width="full" minWidth={0} flexShrink={0}>
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>E-book reader</Heading>
        <label id="book-count" color={theme().muted} fontSize={14}>
          {t("Books · {count}", { count: shelf.count() })}
        </label>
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
                placeholder={t("Title, author or filename")} onPick={choose} />
              <row flexWrap={true} gap={6}>
                <Action id="book-prev" compact onClick={() => move(-1)}>Previous book</Action>
                <Action id="book-next" compact onClick={() => move(1)}>Next book</Action>
              </row>
            </Show>
            <label id="book-selection" fontSize={14} color={theme().muted}>
              {t("On shelf · {name}", { name: book()?.name ?? "" })}
            </label>
            <Show when={book()?.id !== state().current?.id}>
              <label fontWeight="semibold" color={theme().ink}>{book()?.title}</label>
              <Show when={book()?.author}>
                <label color={theme().muted} fontSize={14}>{book()?.author}</label>
              </Show>
              <Action id="book-select" primary onClick={() => request("books_select", { id: book()?.id })}>Open book</Action>
            </Show>
            <RemoveItem id="book" removal={removal()} label={t("Remove from shelf")}
              warning={t("Remove {name} and its bookmarks? Saved excerpts and the original in Home stay.", { name: book()?.name ?? "" })} />
          </column>
        </Show>
        <column width={390} flexGrow={4} flexShrink={1} minWidth={236} gap={16} padding={6}>
          <Show when={state().current} fallback={
            <label id="book-empty" color={theme().muted}>{t("Open a book to start reading.")}</label>
          }>
            <row align="center" justify="between" gap={8} flexWrap={true}>
              <ReadingSize id="book" size={size()} onChange={setSize} />
              <Action id="book-bookmark" onClick={toggleBookmark}>
                {bookmarks().marked ? t("Remove bookmark") : t("Bookmark")}
              </Action>
            </row>
            <column gap={6} minWidth={0}>
              <label id="book-title" fontSize={26} fontWeight="bold" color={theme().ink}>{state().current?.title}</label>
              <Show when={state().current?.author}>
                <label id="book-author" color={theme().muted}>{state().current?.author}</label>
              </Show>
              <label id="book-chapter" color={theme().muted} fontSize={14}>
                {t("{chapter} · {position} / {total}", {
                  chapter: state().current?.chapter || t("Passage"),
                  position: (state().current?.position ?? 0) + 1,
                  total: state().current?.passages ?? 0,
                })}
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
              <Action id="book-excerpt" primary disabled={excerptFull()} onClick={saveExcerpt}>
                {excerptFull() ? t("Excerpt limit reached") : t("Save excerpt")}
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
          </Show>
          <panel height={1} width="full" background={theme().line} />
          <label id="book-excerpts" fontSize={16} fontWeight="semibold" color={theme().ink}>
            {t("Excerpts · {count}", { count: excerptCount() })}
          </label>
          <Show when={excerptCount() > 1}>
            <WorkList id="excerpt" items={excerpts()} selected={notes().item()}
              title={(note) => note.title + " · " + note.passage}
              keywords={(note) => [note.chapter, note.text]}
              placeholder={t("Search excerpts")} onPick={note => notes().pin(note)} />
          </Show>
          <Show when={notes().item()}>
            <column minWidth={0} padding={14} gap={9} radius={10} background={theme().group}>
              <label id="book-excerpt-location" color={theme().muted} fontSize={13}>
                {notes().item()?.title + " · " + notes().item()?.chapter + " · " + notes().item()?.passage}
              </label>
              <Show when={notes().item()?.revision && !excerptSource()}>
                <label id="book-excerpt-missing" fontSize={13} color={theme().muted}>
                  {t("Source unavailable. You can still export this excerpt.")}
                </label>
              </Show>
              <label id="book-excerpt-text" width="full" color={theme().ink}>{notes().item()?.text}</label>
              <row flexWrap={true} gap={6}>
                <Show when={excerptCount() > 1}>
                  <Action id="book-excerpt-prev" compact onClick={() => notes().move(-1)}>Previous excerpt</Action>
                  <Action id="book-excerpt-next" compact onClick={() => notes().move(1)}>Next excerpt</Action>
                </Show>
                <Show when={excerptSource() && excerptSource()?.id !== state().current?.id}>
                  <Action id="book-excerpt-open" compact onClick={openSource}>Open source book</Action>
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

registerMessages("zh-CN", {
  "E-book reader": "电子书阅读器",
  "Books · {count}": "图书 · {count}",
  "Bookshelf": "书架",
  "Title, author or filename": "书名、作者或文件名",
  "Previous book": "上一本图书",
  "Next book": "下一本图书",
  "On shelf · {name}": "在书架上 · {name}",
  "Open book": "打开图书",
  "Remove from shelf": "从书架移除",
  "Remove {name} and its bookmarks? Saved excerpts and the original in Home stay.": "移除 {name} 及其书签？已保存的摘录和 Home 中的原件会保留。",
  "Open a book to start reading.": "打开一本图书开始阅读。",
  "Remove bookmark": "移除书签",
  "Bookmark": "书签",
  "Passage": "段落",
  "{chapter} · {position} / {total}": "{chapter} · {position} / {total}",
  "Previous page": "上一页",
  "Next page": "下一页",
  "Excerpt limit reached": "已达到摘录上限",
  "Save excerpt": "保存摘录",
  "Previous bookmark": "上一个书签",
  "Next bookmark": "下一个书签",
  "Excerpts · {count}": "摘录 · {count}",
  "Search excerpts": "搜索摘录",
  "Source unavailable. You can still export this excerpt.": "来源不可用。你仍然可以导出此摘录。",
  "Previous excerpt": "上一条摘录",
  "Next excerpt": "下一条摘录",
  "Open source book": "打开来源图书",
  "Go to passage": "前往段落",
  "Export excerpt": "导出摘录",
});
