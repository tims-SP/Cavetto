// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, flush, Show } from "solid-js";
import { start, Heading, Action, theme } from "./app.tsx";
import { ReadingJump, ReadingSize, WorkList } from "./work-list.tsx";
import { MediaFeedback, MediaImport, RecoveryStatus, RemoveItem } from "./media-workspace.tsx";
import { mediaTitles } from "./media-titles.ts";
import { createCursor, createImportCursor, createRemoval, publicMediaReceipt } from "./media-selection.ts";

import { Button, Input } from "../../packages/ui-kit/solid/index.js";
import { acceptBookChunk, beginBookSearch, searchText } from "./book-search.ts";
import type { BookSearchState } from "./book-search.ts";
import { formatBookExport } from "./source-excerpt.ts";
import { BoardDocumentTransport } from "./board-document-transport.ts";
import { passageAnnotationValue, readPassageAnnotation } from "./book-annotations.ts";
import { defaultAppearance, pageColors, pageTones, savedAppearance, type Appearance } from "./book-appearance.ts";
import { chapterTargets } from "./book-chapters.ts";

const excerptDocuments = new BoardDocumentTransport();
const MAX_EXCERPTS = 500;
let receivePassages: (value: unknown) => boolean = () => false;

interface BookSummary {
  missingCopy?: boolean;
  revision?: string;
  id: string;
  name: string;
  title: string;
  author: string;
  passages: number;
  context?: string;
}

interface BookCurrent {
  id: string;
  revision: string;
  title: string;
  author: string;
  chapter: string;
  chapterWindow?: unknown;
  chapterStarts?: unknown;
  position: number;
  passages: number;
  text: string;
  bookmarks?: number[];
  annotation?: unknown;
  annotationWindow?: { previous?: number | null; next?: number | null } | null;
  annotationLegacy?: boolean;
}

interface BookState {
  viewPreferences?: unknown;
  recovery?: { available: boolean; error: string };
  shelf: BookSummary[];
  available?: string[];
  importFormats?: string[];
  epubVersions?: Record<string, string>;
  epubImportBusy?: boolean;
  recentImport?: string;
  current?: BookCurrent | null;
  canCollect?: boolean;
  excerptRemoval?: {epoch: string; boardRequiresSource?: boolean};
  excerpts?: Array<{ key?: string; index: number; title: string; chapter: string; passage: number; text: string; revision?: string; matchesCurrent?: boolean | null }>;
  status?: string;
  receipt?: Record<string, unknown> | null;
  sharingSetup?: {update?: "available" | "confirm" | null; sharing:string; status?:string};
}

start<BookState>({ shelf: [], available: [], current: null, excerpts: [] }, (state, request) => {
  const [temporary, setTemporary] = createSignal(defaultAppearance);
  const saved = createMemo(() => savedAppearance(state().viewPreferences));
  const appearance = () => saved()?.settings ?? temporary();
  const tone = () => pageTones[appearance().tone];
  const colors = () => pageColors(appearance().tone, theme());
  const [query, setQuery] = createSignal("");
  // The host retires its read cursor on a publication change. Keep the query,
  // but never revive the old scan when the same book is reopened.
  const publication = createMemo(() => {
    const current = state().current;
    return current && JSON.stringify([current.id, current.revision]);
  });
  const [search, setSearch] = createSignal<BookSearchState | undefined>(() => {
    publication();
    return undefined;
  });
  const [searchError, setSearchError] = createSignal("");
  function draftPage(draft: Pick<BookCurrent, "id" | "revision" | "position">) {
    const current = state().current;
    return current && draft.id === current.id && draft.revision === current.revision &&
      draft.position === current.position ? current : undefined;
  }
  const [noteEditor, setNoteEditor] = createSignal<{
    id:string; revision:string; position:number; expected:unknown; draft:string; session:symbol;
    submitted?: ReturnType<typeof passageAnnotationValue>;
  } | undefined>(draft => {
    // A retry or a different open page can keep this draft. Reimporting
    // a removed copy can reuse both its ID and its parsed revision.
    const shelf = state().shelf;
    if (!draft || !shelf.some(entry => entry.id === draft.id && (!entry.context || entry.context === draft.revision))) return;
    if (draft.submitted === undefined) return draft;
    // Only this editor's submission can advance its prior annotation.
    // Keep any text typed since Save. Retire the pending value on a page change or conflict.
    const { submitted, ...rest } = draft;
    const current = draftPage(draft);
    if (!current) return rest;
    const confirmed = current.annotation ?? null;
    const value = JSON.stringify(confirmed);
    if (value === JSON.stringify(draft.expected)) return draft;
    return value === JSON.stringify(submitted) ? { ...rest, expected: confirmed } : rest;
  });
  const currentAnnotation = createMemo(() => readPassageAnnotation(state().current?.annotation));
  const editor = () => {
    const draft = noteEditor();
    return draft && draftPage(draft) ? draft : undefined;
  };
  const hasUnsavedNote = createMemo(() => {
    const draft = editor(), confirmed = currentAnnotation();
    return !!draft && !!confirmed && draft.draft !== confirmed.note;
  });
  // Away from the editor only its own confirmed value can describe an unsaved change.
  const otherDraft = createMemo(() => {
    const draft = noteEditor();
    if (draft && !draftPage(draft) && draft.draft !== readPassageAnnotation(draft.expected)?.note) return draft;
  });
  function editNote(page: string, discard?: symbol) {
    flush();
    if (pageKey() !== page || (discard !== undefined && replaceNote() !== discard)) return;
    const current = state().current, annotation = currentAnnotation();
    if (!current || !annotation) return;
    if (otherDraft() && discard === undefined) {
      setReplaceNote(Symbol());
      return;
    }
    const draft = editor();
    if (draft && (hasUnsavedNote() || draft.submitted !== undefined)) {
      // Retire held inputs and buttons without rebasing a draft on somebody else's annotation.
      setNoteEditor({...draft, session:Symbol()});
      return;
    }
    setNoteEditor({session:Symbol(), id:current.id, revision:current.revision, position:current.position,
      expected:current.annotation ?? null, draft:annotation.note});
    setNoteError("");
  }
  function storeAnnotation(highlight: boolean, note: string, expected: unknown) {
    const current = state().current;
    if (!current) return;
    try {
      const value = passageAnnotationValue({highlight, note});
      request("books_annotation", {id:current.id, revision:current.revision, position:current.position, expected, value});
      setNoteError("");
      // A highlight writes the same slot as the note. Keep the draft, but
      // let its own matching confirmation advance the next save's precondition.
      const draft = editor();
      if (draft && JSON.stringify(draft.expected) === JSON.stringify(expected)) {
        setNoteEditor({...draft, submitted:value});
      }
    } catch (error) {
      setNoteError(error instanceof RangeError ? error.message : "Could not save this note. Try again.");
    }
  }
  function toggleHighlight(page: string) {
    flush();
    if (pageKey() !== page) return;
    const current = state().current, annotation = currentAnnotation();
    if (current && annotation) storeAnnotation(!annotation.highlight, annotation.note, current.annotation ?? null);
  }
  function currentEditor(session: symbol) {
    flush();
    const draft = editor();
    return draft?.session === session ? draft : undefined;
  }
  function saveNote(session: symbol, enter?: { page: string; value: string }) {
    const draft = currentEditor(session);
    if (!draft || (enter && (pageKey() !== enter.page || enter.value !== draft.draft))) return;
    const prior = readPassageAnnotation(draft.expected);
    if (!prior) return;
    const annotation = currentAnnotation();
    if (annotation?.highlight === prior.highlight && annotation.note === draft.draft) {
      setNoteError("");
      return;
    }
    const confirmed = state().current?.annotation ?? null;
    if (JSON.stringify(confirmed) !== JSON.stringify(draft.expected)) {
      setNoteError("This passage changed. Close and reopen the note before saving.");
      return;
    }
    storeAnnotation(prior.highlight, draft.draft, draft.expected);
  }
  let searchToken = 0;
  const currentSearch = () => {
    const found = search();
    const current = state().current;
    return found && current && found.id === current.id && found.revision === current.revision &&
      found.query === searchText(query()).trim() ? found : undefined;
  };
  const searching = () => {
    const scan = currentSearch();
    return !!scan && !scan.complete && !scan.error;
  };
  function findText(page: string, submitted?: string) {
    flush();
    const current = state().current;
    if (!current || pageKey() !== page || searching()) return;
    // Rune submits the editor text on Enter. Never search a newer draft on its behalf.
    if (submitted !== undefined && (!submitted.trim() || submitted !== query())) return;
    try {
      const scan = beginBookSearch(current.id, current.revision, ++searchToken, query());
      setSearch(scan);
      setSearchError("");
      request("books_search", {id:scan.id, revision:scan.revision, token:scan.token, query:scan.query});
    } catch {
      setSearchError("Enter up to 256 characters to search this book.");
    }
  }
  function changeQuery(value: string) {
    setQuery(value);
    setSearch(undefined);
    setSearchError("");
    request("books_cancel_search");
  }
  receivePassages = value => {
    const prior = currentSearch();
    if (!prior) return false;
    const next = acceptBookChunk(prior, value);
    if (!next) return false;
    setSearch(next);
    return !next.error;
  };
  function locateMatch(forward: boolean) {
    const current = state().current;
    const scan = currentSearch();
    if (!current || !scan?.complete || scan.error || !scan.matches.length) return;
    const position = forward
      ? scan.matches.find(at => at > current.position) ?? scan.matches[0]
      : scan.matches.findLast(at => at < current.position) ?? scan.matches.at(-1);
    if (position !== undefined) request("books_locate", {id:current.id, revision:current.revision, position});
  }
  const files = createImportCursor(() => state().available, () => state().shelf, () => state().recentImport);
  const shelf = createCursor(() => state().shelf, book => book.id, () => state().current?.id);
  const titles = createMemo(() => mediaTitles(state().shelf.map(({ id, title, name }) => ({
    id, name: title || name, meta: title && title !== name ? name : "",
  }))));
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
  // A reimport can reuse the shelf ID with a different reading context.
  const removal = createRemoval(book, id => request("books_remove", { id }),
    files.item, publication, () => book()?.context);
  const excerpts = () => state().excerpts ?? [];
  const recoveredExport = createMemo(() => {
    const receipt = state().receipt;
    if (receipt?.status !== "recovered") return;
    const { file, bytes, sha256, warning } = publicMediaReceipt(receipt);
    if (typeof sha256 !== "string" || file !== "Documents/books/excerpt-" + sha256.slice(0, 12) + ".md" ||
        typeof bytes !== "number" || !bytes || bytes > 64 * 1024 || warning !== "index_update_failed") return;
    return { status: "recovered", file, bytes, sha256, warning };
  });
  // A denied snapshot has no rows. Keep only an ordinal, never the private text.
  // A confirmed append changes the count and releases the previous selection.
  const excerptCount = createMemo(() => excerpts().length);
  // A raw book ID can survive a TXT/Markdown replacement. Scope manual
  // selection to the parsed book and keep the provider's original index.
  // Open source first restores the book checkpoint. Carry only the locator
  // across that response, and only pin a quotation the host checked there.
  type Opening = { id: string; revision: string; index: number; passage: number; key: string | undefined; count: number };
  let openingSource: Opening | undefined;
  const selectionScope = createMemo<{ scope: string; pin: number | undefined } | undefined>(previous => {
    const current = state().current;
    const opening = openingSource;
    const match = opening && opening.count === excerptCount() && sourceBook(opening)?.id === opening.id
      ? excerpts().find(note => note.index === opening.index && note.key === opening.key &&
          note.passage === opening.passage && note.revision === opening.revision)
      : undefined;
    // Retire the request when its own publication arrives or its evidence
    // disappears. Other publications can still have a reply in flight.
    if (!match || !current || current.id === opening?.id) openingSource = undefined;
    if (!excerptCount()) return previous;
    const scope = JSON.stringify([current?.id, current?.revision, excerptCount()]);
    // The host can refresh the old book before it sends the requested book.
    if (previous?.scope === scope) return previous;
    const confirmed = opening && current?.id === opening.id && current.revision === opening.revision &&
      match?.matchesCurrent === true;
    return { scope, pin: confirmed ? match.index : undefined };
  });
  const [pinnedIndex, pinIndex] = createSignal<number | undefined>(() => selectionScope()?.pin);
  function selectNote(index: number | undefined) {
    // A later choice on the requested book supersedes the original locator.
    // Do not rely on the last excerpt being the one the reader selected.
    const pending = openingSource;
    if (pending) {
      const note = excerpts().find(item => item.index === index);
      openingSource = note?.revision === pending.revision && sourceBook(note)?.id === pending.id
        ? { ...pending, index: note.index, passage: note.passage, key: note.key }
        : undefined;
    }
    pinIndex(index);
  }
  const preferredNote = createMemo(() => {
    const current = state().current;
    const items = excerpts();
    if (!current) return items.at(-1);
    const match = items.findLast(note => note.revision === current.revision && note.matchesCurrent === true);
    if (match) return match;
    // Legacy hosts without match flags expose a library browser. Paging
    // must not change its selection before an explicit Save excerpt.
    if (items.every(note => note.matchesCurrent === undefined)) return items.at(-1);
    // A lone legacy Web snapshot can still be exported as an orphan.
    // Its raw digest never grants passage navigation.
    const only = items.length === 1 ? items[0] : undefined;
    if (only?.matchesCurrent === null && only.revision &&
        only.revision === state().shelf.find(entry => entry.id === current.id)?.revision) return only;
  });
  // With no match, leave the selection empty until the reader picks a snapshot.
  const selectedNote = createMemo(() => {
    const index = pinnedIndex();
    return (index === undefined ? undefined : excerpts().find(note => note.index === index)) ?? preferredNote();
  });
  function moveNote(step: -1 | 1) {
    const note = selectedNote();
    const items = excerpts();
    if (!note || !items.length) return;
    selectNote(items[(items.indexOf(note) + step + items.length) % items.length]?.index);
  }
  // A delayed pointer event must stay tied to the reading position or quotation that created it.
  const chapters = createMemo(() => chapterTargets(state().current));
  const pageKey = createMemo(() => {
    const page = state().current;
    return page && JSON.stringify([page.id, page.revision, page.position, page.passages, page.text, chapters()]);
  });
  // Repeating the same projection can allocate a fresh annotation object.
  const replacementTarget = createMemo(() => otherDraft() ? JSON.stringify(state().current?.annotation ?? null) : undefined);
  const [replaceNote, setReplaceNote] = createSignal<symbol | undefined>(() => {
    pageKey();
    otherDraft();
    replacementTarget();
    return undefined;
  });
  // A local rejection supersedes the previous host result until the next
  // action updates the status or the reader leaves this passage.
  const hostStatus = createMemo(() => state().status);
  const [noteError, setNoteError] = createSignal<string>(() => {
    pageKey();
    hostStatus();
    return "";
  });
  const actionStatus = () => {
    if (noteError()) return "Annotation not saved";
    const status = hostStatus();
    // A highlight and a saved note share the same host acknowledgement.
    return hasUnsavedNote() && status === "Passage annotations saved"
      ? "Earlier annotation saved. This note has unsaved edits." : status;
  };
  const noteKey = () => {
    const note = selectedNote();
    return note && JSON.stringify([publication(), note.index, note.key, note.revision, note.passage, note.text,
      note.title, note.chapter, state().excerptRemoval?.epoch]);
  };
  // A positional index can be reused after a deletion. Scope the confirmation
  // to the host's current index revision and this uninterrupted selection.
  const removableExcerpt = createMemo(() => {
    const source = state(), note = selectedNote(), epoch = source.excerptRemoval?.epoch;
    if (source.recovery || source.epubImportBusy || !note || typeof epoch !== "string" || !epoch ||
        typeof note.key !== "string" || !/^[a-f0-9]{64}$/.test(note.key) ||
        !Number.isSafeInteger(note.index) || note.index < 0 || !source.excerpts?.includes(note)) return;
    return {id: note.key, name: note.title, index: note.index, epoch};
  });
  const excerptRemoval = createRemoval(removableExcerpt, key => {
    const target = removableExcerpt();
    if (target?.id === key) request("books_remove_excerpt", {index:target.index, key, epoch:target.epoch});
  }, noteKey, () => state().excerptRemoval?.boardRequiresSource ? "linked" : "copy");
  const bookmarks = createMemo(() => {
    const current = state().current;
    const marks = current?.bookmarks ?? [];
    const here = current?.position ?? 0;
    return {
      marks,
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
  // Raw-byte IDs remain stable, but only a matching parsed context may locate an excerpt.
  function sourceBook(note: { revision?: string; passage: number }) {
    if (!note.revision || !/^[0-9a-f]{64}$/.test(note.revision) || !Number.isSafeInteger(note.passage)) return;
    const matches = state().shelf.filter(entry => entry.context === note.revision);
    const source = matches[0];
    if (matches.length !== 1 || !source || source.missingCopy ||
        !Number.isSafeInteger(source.passages) || note.passage < 1 || note.passage > source.passages) return;
    return source;
  }
  const excerptSource = createMemo(() => {
    const note = selectedNote();
    const source = note && sourceBook(note);
    if (!source) return;
    // matchesCurrent describes the open book, not other shelf entries.
    const current = state().current;
    if (source.id === current?.id && (current.revision !== note.revision || note.matchesCurrent === false)) return;
    return source;
  });
  // Opening a highlighted book changes the reading context without moving
  // the shelf cursor. Retire its removal prompt even if opening fails.
  function openBook(source: BookSummary | undefined, opening?: Opening) {
    if (!source || source.id === state().current?.id) return;
    choose(source);
    openingSource = opening;
    // Open the saved checkpoint first. Only the returned Host state can
    // tell us the correct delta for a subsequent Go to passage action.
    request("books_select", { id: source.id });
  }
  function openExcerptSource() {
    const note = selectedNote();
    const source = excerptSource();
    if (!note?.revision || !source || source.id === state().current?.id) return;
    openBook(source, { id: source.id, revision: note.revision, index: note.index,
      passage: note.passage, key: note.key, count: excerptCount() });
  }
  function excerptPosition() {
    const current = state().current;
    const note = selectedNote();
    if (!current || !note || note.revision !== current.revision || excerptSource()?.id !== current.id) return;
    const position = note.passage - 1;
    if (position >= 0 && position < current.passages && position !== current.position) return position;
  }
  function jump(position: number | undefined, page?: string) {
    // A relative button belongs to its rendered passage. The host checks
    // the book revision, which can stay the same across a queued page turn.
    if (page !== undefined) {
      flush();
      if (pageKey() !== page) return;
    }
    const current = state().current;
    if (!current || position === undefined || position < 0 || position >= current.passages) return;
    removal().cancel();
    request("books_locate", {id:current.id, revision:current.revision, position});
  }
  const canLocate = createMemo(() => {
    const current = state().current;
    return !!current?.id && /^[0-9a-f]{64}$/.test(current.revision) &&
      Number.isSafeInteger(current.passages) && current.passages > 1 &&
      Number.isSafeInteger(current.position) && current.position >= 0 && current.position < current.passages &&
      state().shelf.some(entry => entry.id === current.id && !entry.missingCopy &&
        entry.context === current.revision && entry.passages === current.passages);
  });
  function locate(page: string, position: number, bookmarkIndex?: number) {
    flush();
    if (pageKey() !== page || !canLocate() || !Number.isSafeInteger(position) || position === state().current?.position) return;
    if (bookmarkIndex !== undefined && bookmarks().marks[bookmarkIndex] !== position) return;
    jump(position);
  }
  // The host supplies only the adjacent saved positions. Use one-based numbers
  // as the button keys so a note at offset zero is still a visible destination.
  const annotationNumbers = createMemo(() => {
    const current = state().current;
    if (!current?.annotationWindow || !canLocate()) return;
    const {previous, next} = current.annotationWindow;
    if (previous == null && next == null) return;
    if (previous != null && (!Number.isSafeInteger(previous) || previous < 0 || previous >= current.position)) return;
    if (next != null && (!Number.isSafeInteger(next) || next <= current.position || next >= current.passages)) return;
    return {previous: previous == null ? undefined : previous + 1, next: next == null ? undefined : next + 1};
  });
  function locateAnnotation(page: string, direction: "previous" | "next", number: number) {
    flush();
    if (annotationNumbers()?.[direction] === number) locate(page, number - 1);
  }
  const returnableDraft = createMemo(() => {
    const draft = otherDraft(), current = state().current;
    if (draft && current && canLocate() && draft.id === current.id && draft.revision === current.revision &&
        Number.isSafeInteger(draft.position) && draft.position >= 0 && draft.position < current.passages) return draft;
  });
  function turnPage(page: string, step: -1 | 1) {
    const current = state().current;
    if (current) jump(current.position + step, page);
  }
  function changeAppearance(patch: Partial<Pick<Appearance, "size" | "tone">>) {
    removal().cancel();
    const settings = { ...appearance(), ...patch };
    const prior = saved();
    if (!prior) {
      setTemporary(settings);
      return;
    }
    request("store_view_preferences", { expected: prior.expected, value: JSON.stringify(settings) });
  }
  const importUnavailable = () => {
    const path = files.item();
    const extension = path?.split(".").at(-1)?.toLowerCase();
    if (path && extension === "epub" && state().epubVersions?.[path]) return false;
    return extension !== undefined && state().importFormats?.includes(extension) === false;
  };
  function importBook() {
    const path = files.item();
    if (!path || importUnavailable() || state().epubImportBusy) return;
    removal().cancel();
    shelf.follow();
    const candidateVersion = state().epubVersions?.[path];
    request("books_import", candidateVersion ? { path, candidateVersion } : { path });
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
      note.revision === current.revision && note.passage === current.position + 1
      && note.text === current.text && note.matchesCurrent !== false);
  });
  const excerptFull = () => excerptCount() >= MAX_EXCERPTS && !savedExcerpt();
  function saveExcerpt() {
    const current = state().current;
    if (!current?.revision || excerptFull()) return;
    removal().cancel();
    const existing = savedExcerpt();
    if (existing) {
      selectNote(existing.index);
      return;
    }
    // Append only against the confirmed library snapshot. A replay with
    // the same index cannot create another copy.
    request("books_excerpt", { revision: current.revision, position: current.position, index: excerptCount() });
  }
  function exportExcerpt(binding: string) {
    flush();
    const note = selectedNote();
    if (note && noteKey() === binding) request("books_export", { index: note.index });
  }
  // The same bytes may be parsed as TXT or Markdown. Keep late shelf events
  // tied to both the open publication and the row that was actually shown.
  function shelfKey(entry: BookSummary) {
    return JSON.stringify([publication(), entry.id, entry.context || entry.name]);
  }
  function openTarget() {
    const entry = book();
    return entry && shelfKey(entry);
  }
  function pickBook(entry: BookSummary, index: number) {
    const key = shelfKey(entry);
    flush();
    const row = state().shelf[index];
    if (row && shelfKey(row) === key) choose(row);
  }
  function choose(entry: BookSummary) {
    openingSource = undefined;
    removal().cancel();
    shelf.pin(entry);
    recovery()?.pick(entry.id);
  }
  const desk = () => (
    <column id="books" data-books-sharing="v2" data-books-excerpt-export="v1" data-books-draft-echo="v1" gap={15} width="full" minWidth={0} flexShrink={0}>
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>E-book reader</Heading>
        <label id="book-count" color={theme().muted} fontSize={14}>{"Books · " + shelf.count()}</label>
      </row>
      <Show when={state().sharingSetup}>
        <column gap={8} minWidth={0}>
          <Show when={state().sharingSetup?.sharing === "needs_update"}>
            <label id="book-sharing-update-needed" color={theme().muted}>Sharing excerpts with Board requires a Books update and a separate connection review.</label>
          </Show>
          <Show when={state().sharingSetup?.update === "available"}>
            <Action id="book-update-review" onClick={() => request("review_books_update")}>Review Books update</Action>
          </Show>
          <Show when={state().sharingSetup?.update === "confirm"}>
            <column gap={8} padding={10} background={theme().group} radius={8}>
              <label color={theme().ink}>Update Books to declare its Board connection? Your books, notes and excerpts stay. Sharing remains off until you approve Books to Board in Apps.</label>
              <row gap={8} flexWrap={true}>
                <Action id="book-update-cancel" onClick={() => request("cancel_books_update")}>Cancel</Action>
                <Action id="book-update-confirm" primary onClick={() => request("confirm_books_update")}>Update Books</Action>
              </row>
            </column>
          </Show>
          <Show when={state().sharingSetup?.sharing === "review"}>
            <label id="book-sharing-review-needed" color={theme().muted}>Review Books to Board in Apps to allow sharing excerpts.</label>
          </Show>
          <Show when={state().sharingSetup?.status}>
            <label id="book-update-status" color={theme().muted}>{state().sharingSetup?.status}</label>
          </Show>
        </column>
      </Show>
      <MediaImport id="book" candidates={files} available={!!state().available?.length}
        onImport={importUnavailable() || state().epubImportBusy ? undefined : importBook} />
      <Show when={state().epubImportBusy}>
        <Action id="book-cancel-import" onClick={() => request("books_cancel_import")}>Cancel EPUB import</Action>
      </Show>
      <Show when={importUnavailable()}>
        <label id="book-import-unavailable" role="status" color={theme().muted}>
          {state().epubVersions
            ? "This EPUB has no verified Home version. Copy a new file in Files, or open it in native Books."
            : "This format cannot be imported in Web Books. To import EPUB, use native Books."}
        </label>
      </Show>
      <panel height={1} width="full" background={theme().line} />
      <row id="book-desk" gap={18} align="start" minWidth={0} flexWrap={true}>
        <Show when={shelf.count() > 0}>
          <column width={258} flexGrow={1} flexShrink={1} minWidth={214} gap={12}
            padding={12} radius={12} background={theme().group}>
            <Heading level={3}>Bookshelf</Heading>
            <Show when={shelf.count() > 1}>
              <WorkList id="book" items={state().shelf} selected={book()} itemKey={shelfKey}
                title={(entry: BookSummary) => entry.title || entry.name}
                rowLabel={entry => titles().get(entry.id)?.row ?? entry.name}
                keywords={(entry: BookSummary) => [entry.author, entry.name].filter(part => part)}
                placeholder="Title, author or filename" onPick={pickBook} />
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
                <Show when={openTarget()} keyed>
                  {target => (
                    <Action id="book-select" primary onClick={() => {
                      flush();
                      if (openTarget() === target) openBook(book());
                    }}>Open book</Action>
                  )}
                </Show>
                <Show keyed when={book()?.missingCopy && book()?.id}>{id => (
                  <column gap={6}>
                    <label color={theme().muted}>Restore from the original Home file to keep your bookmarks.</label>
                    <Action id="book-restore-copy" onClick={() => {
                      const entry = book();
                      if (!entry?.missingCopy || entry.id !== id) return;
                      removal().cancel();
                      request("books_import", { path: entry.name });
                    }}>Restore copy</Action>
                  </column>
                )}</Show>
              </Show>
              <RemoveItem id="book" removal={removal} label="Remove from shelf"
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
            {page => (
              <column width="full" minWidth={0} gap={16}>
            <row align="center" justify="between" gap={8} flexWrap={true}>
              <ReadingSize id="book" size={appearance().size} onChange={size => changeAppearance({ size })} />
              <Action id="book-theme" compact onClick={() => changeAppearance({ tone: tone().next })}>
                {"Page · " + tone().label}
              </Action>
              <Action id="book-bookmark" onClick={toggleBookmark}>
                {bookmarks().marked ? "Remove bookmark" : "Bookmark"}
              </Action>
            </row>
            <column gap={8} minWidth={0}>
              <Input id="book-text-search" name="Search whole book" theme={theme().name}
                placeholder="Type and press Enter" value={query()} onInput={changeQuery}
                onChange={value => findText(page, value)} />
              <row gap={8} flexWrap={true}>
                <Action id="book-find-text" disabled={searching()} onClick={() => findText(page)}>Search whole book</Action>
                <Show when={searching()}>
                  <Action id="book-search-cancel" quiet onClick={() => changeQuery(query())}>Cancel search</Action>
                </Show>
                <Show when={currentSearch()?.complete && currentSearch()?.matches.length}>
                  <Action id="book-match-prev" quiet onClick={() => locateMatch(false)}>Previous match</Action>
                  <Action id="book-match-next" onClick={() => locateMatch(true)}>Next match</Action>
                </Show>
              </row>
              <label id="book-text-matches" color={theme().muted}>
                {searchError() || currentSearch()?.error || (currentSearch()?.complete
                  ? "Matching passages · " + currentSearch()?.matches.length
                  : currentSearch() ? "Searching whole book · " + currentSearch()?.next + " / " + currentSearch()?.total : "")}
              </label>
            </column>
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
            <panel width="full" padding={8} radius={6}
              background={currentAnnotation()?.highlight ? colors().highlight : colors().background}>
              <label id="book-passage" width="full" selectable fontSize={appearance().size} color={colors().ink}>{state().current?.text || ""}</label>
            </panel>
            <Show when={!saved()}>
              <label id="book-view-temporary" role="status" fontSize={14} color={theme().muted}>
                Page settings apply only while Books stays open.
              </label>
            </Show>
            <Show when={currentAnnotation()} fallback={
              <label id="book-annotation-unavailable" color={theme().bad}>{state().current?.annotationLegacy
                ? "Earlier notes are retained. Their book format could not be verified, so they have not been applied."
                : "Could not read annotations. Saved data is unchanged."}</label>
            }>
              <row gap={8} flexWrap={true}>
                <Action id="book-highlight" onClick={() => toggleHighlight(page)}>
                  {currentAnnotation()?.highlight ? "Clear highlight" : "Highlight passage"}
                </Action>
                <Show when={!replaceNote()}>
                  <Action id="book-edit-note" quiet onClick={() => editNote(page)}>Edit passage note</Action>
                </Show>
              </row>
              <Show when={replaceNote()} keyed>{token => (
                <column gap={6}>
                  <label id="book-note-replace" role="status" color={theme().warn}>
                    Another passage has an unsaved note. Discard that draft to edit here?
                  </label>
                  <row gap={8} flexWrap={true}>
                    <Action id="book-keep-draft" onClick={() => {
                      flush();
                      if (replaceNote() === token) setReplaceNote(undefined);
                    }}>Keep draft</Action>
                    <Action id="book-discard-draft" danger onClick={() => editNote(page, token)}>Discard and edit</Action>
                  </row>
                </column>
              )}</Show>
              <Show when={noteError()}><label id="book-note-error" role="status" color={theme().bad}>{noteError()}</label></Show>
              <Show when={currentAnnotation()?.note} keyed>{note => (
                <label id="book-note" color={theme().ink} selectable>{note}</label>
              )}</Show>
              <Show when={editor()?.session} keyed>{session => (
                <column gap={8}>
                  <label color={theme().muted}>Press Enter to save this note.</label>
                  <Input id="book-note-draft" name="Note for this passage" theme={theme().name}
                    onChange={value => saveNote(session, { page, value })}
                    value={editor()?.draft ?? ""} onInput={value => {
                      const draft = editor();
                      if (draft?.session === session) setNoteEditor({...draft, draft:value});
                    }} />
                  <row gap={8} flexWrap={true}>
                    <Action id="book-save-note" onClick={() => saveNote(session)}>Save note</Action>
                    <Action id="book-cancel-note" quiet onClick={() => {
                      if (!currentEditor(session)) return;
                      setNoteEditor(undefined);
                      setNoteError("");
                    }}>Close note</Action>
                    <Show when={hasUnsavedNote()}>
                      <label id="book-note-unsaved" role="status" color={theme().muted}>Unsaved note changes</label>
                    </Show>
                  </row>
                </column>
              )}</Show>
            </Show>
            <row flexWrap={true} gap={8}>
              <Show when={(state().current?.position ?? 0) > 0}>
                <Action id="book-page-prev" onClick={() => turnPage(page, -1)}>Previous page</Action>
              </Show>
              <Show when={(state().current?.position ?? 0) + 1 < (state().current?.passages ?? 0)}>
                <Action id="book-page-next" onClick={() => turnPage(page, 1)}>Next page</Action>
              </Show>
              <Show when={returnableDraft()} keyed>{draft => (
                <Button id="book-return-draft" size="sm" variant="outline" theme={theme().name}
                  label={"Return to draft · " + (draft.position + 1)} onClick={() => {
                    if (returnableDraft() === draft) locate(page, draft.position);
                  }} />
              )}</Show>
              <Action id="book-excerpt" primary disabled={excerptFull()} onClick={saveExcerpt}>
                {excerptFull() ? "Excerpt limit reached" : "Save excerpt"}
              </Action>
              <Show when={canLocate()}>
                <ReadingJump id="book-jump" unit="Passage" count={state().current?.passages ?? 0}
                  position={state().current?.position ?? 0} onJump={position => locate(page, position)}>
                  <Show when={annotationNumbers()}>
                    <label fontSize={13} color={theme().muted}>Notes and highlights</label>
                    <row gap={6} flexWrap={true}>
                      <Show when={annotationNumbers()?.previous} keyed>{number => (
                        <Button id="book-annotation-prev" size="sm" variant="outline" theme={theme().name}
                          name={"Previous note or highlight, passage " + number} label={"Previous · " + number}
                          onClick={() => locateAnnotation(page, "previous", number)} />
                      )}</Show>
                      <Show when={annotationNumbers()?.next} keyed>{number => (
                        <Button id="book-annotation-next" size="sm" variant="outline" theme={theme().name}
                          name={"Next note or highlight, passage " + number} label={"Next · " + number}
                          onClick={() => locateAnnotation(page, "next", number)} />
                      )}</Show>
                    </row>
                  </Show>
                  <Show when={bookmarks().marks.length}>
                    <WorkList id="book-bookmarks" items={bookmarks().marks} selected={state().current?.position}
                      itemKey={mark => String(mark)} title={mark => "Passage " + (mark + 1)}
                      placeholder="Filter bookmarks" onPick={(mark, index) => locate(page, mark, index)} />
                  </Show>
                </ReadingJump>
              </Show>
            </row>
            <Show when={chapters()}>
              <row flexWrap={true} gap={8}>
                <Show when={chapters()?.previous !== undefined}>
                  <Action id="book-chapter-prev" compact quiet onClick={() => jump(chapters()?.previous, page)}>Previous chapter</Action>
                </Show>
                <Show when={chapters()?.start !== undefined}>
                  <Action id="book-chapter-start" compact quiet onClick={() => jump(chapters()?.start, page)}>Chapter start</Action>
                </Show>
                <Show when={chapters()?.next !== undefined}>
                  <Action id="book-chapter-next" compact quiet onClick={() => jump(chapters()?.next, page)}>Next chapter</Action>
                </Show>
              </row>
            </Show>
                <Show when={bookmarks().previous !== undefined || bookmarks().next !== undefined}>
                  <row flexWrap={true} gap={8}>
                    <Show when={bookmarks().previous !== undefined}>
                      <Action id="book-bookmark-prev" compact quiet onClick={() => jump(bookmarks().previous, page)}>Previous bookmark</Action>
                    </Show>
                    <Show when={bookmarks().next !== undefined}>
                      <Action id="book-bookmark-next" compact quiet onClick={() => jump(bookmarks().next, page)}>Next bookmark</Action>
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
          <Show when={excerptCount() > 1 || (excerptCount() === 1 && !selectedNote())}>
            <WorkList id="excerpt" items={excerpts()} selected={selectedNote()}
              itemKey={note => JSON.stringify([selectionScope()?.scope, note.index, note.key ?? note.revision])}
              title={(note) => note.title + " · " + note.passage}
              keywords={(note) => [note.chapter, note.text]}
              placeholder="Search excerpts" onPick={note => selectNote(note.index)} />
          </Show>
          <Show when={noteKey()} keyed>
            {binding => (
              <column minWidth={0} padding={14} gap={9} radius={10} background={theme().group}>
                <label id="book-excerpt-location" color={theme().muted} fontSize={13}>
                  {selectedNote()?.title + " · " + selectedNote()?.chapter + " · " + selectedNote()?.passage}
                </label>
                <Show when={state().sharingSetup === undefined}>
                  <label id="book-sharing-unavailable" color={theme().muted}>Sharing to Board is unavailable on this host.</label>
                </Show>
                <Show when={selectedNote()?.revision && !excerptSource()}>
                  <label id="book-excerpt-missing" fontSize={13} color={theme().muted}>
                    Source unavailable. You can still export this excerpt.
                  </label>
                </Show>
                <Show when={JSON.stringify([state().current?.id, selectedNote()?.key, selectedNote()?.title, selectedNote()?.chapter])} keyed>{_source => (
                  <label id="book-excerpt-text" width="full" color={theme().ink} selectable>{selectedNote()?.text}</label>
                )}</Show>
                <row flexWrap={true} gap={6}>
                  <Show when={excerptCount() > 1}>
                    <Action id="book-excerpt-prev" compact onClick={() => moveNote(-1)}>Previous excerpt</Action>
                    <Action id="book-excerpt-next" compact onClick={() => moveNote(1)}>Next excerpt</Action>
                  </Show>
                  <Show when={excerptSource() && excerptSource()?.id !== state().current?.id}>
                    <Action id="book-excerpt-open" compact onClick={openExcerptSource}>Open source book</Action>
                  </Show>
                  <Show when={excerptPosition() !== undefined}>
                    <Action id="book-excerpt-return" compact onClick={() => jump(excerptPosition())}>Go to passage</Action>
                  </Show>
                <Show keyed when={selectedNote()?.key}>{key =>
                  <Action id="book-collect" compact disabled={state().canCollect !== true}
                    onClick={() => {const note = selectedNote(); if (state().canCollect === true && note?.key === key) request("books_collect", {index:note.index, key});}}>Add to board</Action>
                }</Show>
                  <Action id="book-export" compact onClick={() => exportExcerpt(binding)}>Export excerpt</Action>
                </row>
                <Show when={removableExcerpt()}>
                  <RemoveItem id="book-excerpt" removal={excerptRemoval} label="Remove excerpt"
                    confirmId={"book-excerpt-remove-confirm-" + removableExcerpt()?.index}
                    warning={"Remove this saved excerpt? The book and exported files stay." +
                      (state().excerptRemoval?.boardRequiresSource
                        ? " Board loses access if this is the last matching excerpt."
                        : " Copies already shared with Board stay.")} />
                </Show>
              </column>
            )}
          </Show>
        </column>
      </row>
      <Show when={recoveredExport()} fallback={<MediaFeedback id="book" status={actionStatus()} receipt={state().receipt} />}>
        {result => (
          <column gap={6} minWidth={0}>
            <RecoveryStatus id="book" status={actionStatus()} />
            <label id="book-receipt" value={JSON.stringify(result())} color={theme().ink}>
              {result().file + " · " + result().bytes + " B"}
            </label>
          </column>
        )}
      </Show>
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
}, {book_passages:value => receivePassages(value), book_excerpt_document:value => excerptDocuments.receive(value),
  book_export_excerpt:formatBookExport});
