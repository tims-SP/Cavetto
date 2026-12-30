// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { source, file } = debugBundle("books");
function openBooks(observe?: (batch: string) => void) {
  const nodes = new Map<string, number>();
  const app = vm.createContext({
    console, setTimeout, clearTimeout, queueMicrotask,
    cavettoEmit(batch: string) {
      observe?.(batch);
      for (const [op, node, attr, value] of JSON.parse(batch)) {
        if (op === "attr" && attr === "id") nodes.set(value, node);
      }
    },
  });
  vm.runInContext(source, app, { filename: file });
  const { __cavettoReceive: receive, __cavettoTick: tick, __cavettoDispatchEvent: dispatch } = app;
  function message(type: string, value?: unknown): unknown {
    const result: unknown = JSON.parse(receive({ type, value }));
    tick();
    return result;
  }
  function node(id: string) {
    const target = nodes.get(id);
    assert.ok(target, id);
    return target;
  }
  function queue(value: object) {
    receive({ type: "state", value });
  }
  function click(publicId: string, targetNodeId?: number) {
    dispatch({ publicId, eventType: "click", targetNodeId });
    tick();
    return message("drain");
  }
  function editNote(value: string, inputEpoch: number) {
    dispatch({ publicId: "book-note-draft", eventType: "input", value, inputEpoch });
    tick();
  }
  return { message, click, node, queue, editNote };
}

// The Web compatibility test imports the real bytes. Here the host projection
// deliberately uses non-contiguous indices to catch accidental renumbering.
function publication(name: string, raw: string, context: string, text: string) {
  const revision = context.repeat(64);
  const shelf = { id: raw.repeat(16), name, title: name, revision: raw.repeat(64), context: revision, passages: 1 };
  const current = { ...shelf, revision, chapter: name, text, position: 0, annotation: { note: "private note" } };
  return { shelf, current, excerpt: { title: name, chapter: name, text, passage: 1, revision } };
}
const a = publication("same.txt", "a", "c", "# A heading");
const md = publication("same.md", "a", "d", "A heading");
const b = publication("other.txt", "b", "e", "Other book");

const probe = { title: "", chapter: "", text: "Cavetto Books export probe", revision: "0".repeat(64), passage: "1" };
const format = "book_export_excerpt";
type Entry = typeof a.excerpt & { index: number };
function checkExport(app: ReturnType<typeof openBooks>, entry: Entry) {
  assert.deepEqual(app.click("book-export"), { action: "books_export", index: entry.index });
  assert.match(String(app.message(format, probe)), /^Cavetto Books export probe\n/);
  const { title, chapter, text, revision, passage } = entry;
  const reply = app.message(format, { title, chapter, text, revision, passage: String(passage) });
  assert.equal(reply, text + "\n\n— " + title + " · " + chapter + " · passage " + passage + " · SHA-256 " + revision + "\n");
  assert.equal(app.message("drain"), null);
  return Buffer.byteLength(String(reply));
}

const first = { ...a.excerpt, index: 7 };
const other = { ...b.excerpt, index: 12 };
const markdown = { ...md.excerpt, index: 23 };
for (const mismatch of [false, null]) {
  function snapshot(book: typeof a, rows: Entry[]) {
    return {
      shelf: [book === md ? md.shelf : a.shelf, b.shelf], current: book.current,
      excerpts: rows.map(row => ({ ...row, matchesCurrent: row.revision === book.current.revision ? true : mismatch })),
    };
  }
  // A saved copy may be open while the user picks a quotation from its
  // source. Native and Web report different values for the unrelated book.
  const reader = openBooks();
  const earlier = { ...first, passage: 2, text: "First quotation" };
  const later = { ...first, index: 17, passage: 3, text: "Last quotation" };
  const original = { ...a.shelf, passages: 3 };
  const loaded = (book: typeof a, selections: Entry[]) => ({
    ...snapshot(book, selections), shelf: [original, b.shelf],
    current: { ...book.current, passages: book === a ? 3 : 1 },
  });
  reader.message("state", loaded(b, [earlier, later]));
  assert.equal(reader.click("book-export"), null);
  reader.click("excerpt-pick-0");
  assert.equal(reader.click("book-excerpt-return"), null);
  assert.deepEqual(reader.click("book-excerpt-open"), { action: "books_select", id: a.shelf.id });
  reader.message("state", loaded(a, [earlier, later]));
  assert.deepEqual(reader.click("book-excerpt-return"),
    { action: "books_locate", id: a.shelf.id, revision: a.current.revision, position: 1 });
  checkExport(reader, earlier);
  // A pinned older quotation survives a refresh of this book. Appending
  // a distinct quotation must release the pin even on the same revision.
  reader.message("state", loaded(a, [earlier, later]));
  checkExport(reader, earlier);
  const appended = { ...later, index: 41, text: "A new quotation" };
  reader.message("state", loaded(a, [earlier, later, appended]));
  checkExport(reader, appended);

  // Intermediate state for the old book must not consume Open source.
  // A newer selection or a withdrawn source must cancel the old locator.
  for (const step of ["refresh", "picker", "move", "shelf", "retract", "withdraw", "append"] as const) {
    const pending = openBooks();
    pending.message("state", loaded(b, [earlier, later]));
    pending.click("excerpt-pick-0");
    assert.deepEqual(pending.click("book-excerpt-open"), { action: "books_select", id: a.shelf.id });
    switch (step) {
      case "refresh": pending.message("state", { ...loaded(b, [earlier, later]), status: "Refreshing" }); break;
      case "picker": pending.click("excerpt-pick-1"); break;
      case "move": pending.click("book-excerpt-next"); break;
      case "shelf": assert.deepEqual(pending.click("book-select"), { action: "books_select", id: a.shelf.id }); break;
      case "retract": pending.message("state", { ...loaded(b, [earlier, later]), shelf: [b.shelf] }); break;
      case "withdraw": pending.message("state", loaded(b, [])); break;
      case "append": break;
    }
    pending.message("state", loaded(a, step === "append" ? [earlier, later, appended] : [earlier, later]));
    const expected = step === "refresh" ? earlier : step === "append" ? appended : later;
    assert.deepEqual(pending.click("book-excerpt-return"),
      { action: "books_locate", id: a.shelf.id, revision: a.current.revision, position: expected.passage - 1 });
    checkExport(pending, expected);
  }

  // The last quotation is also the default. Pick a different one last so
  // that a reset cannot pass as a successful handoff.
  for (const back of ["excerpt-pick-0", "book-excerpt-prev"]) {
    const changedMind = openBooks();
    changedMind.message("state", loaded(b, [earlier, later]));
    changedMind.click("excerpt-pick-0");
    assert.deepEqual(changedMind.click("book-excerpt-open"), { action: "books_select", id: a.shelf.id });
    changedMind.click("excerpt-pick-1");
    changedMind.click(back);
    changedMind.message("state", loaded(a, [earlier, later]));
    checkExport(changedMind, earlier);
    assert.deepEqual(changedMind.click("book-excerpt-return"),
      { action: "books_locate", id: a.shelf.id, revision: a.current.revision, position: 1 });
  }

  // An updated edition of the book being left is not the requested source.
  const refreshed = openBooks();
  refreshed.message("state", loaded(b, [earlier, later]));
  refreshed.click("excerpt-pick-0");
  assert.deepEqual(refreshed.click("book-excerpt-open"), { action: "books_select", id: a.shelf.id });
  const revised = loaded(b, [earlier, later]);
  revised.current.revision = "f".repeat(64);
  refreshed.message("state", revised);
  refreshed.message("state", loaded(a, [earlier, later]));
  checkExport(refreshed, earlier);

  // Two successive Open source requests can cross in flight. The first
  // response must neither restore its old pin nor consume the newer request.
  const c = publication("third.txt", "c", "f", "Third publication");
  const selected = { ...c.excerpt, index: 26, passage: 2 };
  const recent = { ...c.excerpt, index: 39, passage: 3 };
  const shelf = [original, b.shelf, { ...c.shelf, passages: 3 }];
  const library = (book: typeof a) => ({
    ...snapshot(book, [earlier, later, selected, recent]), shelf,
    current: { ...book.current, passages: book === b ? 1 : 3 },
  });
  const queued = openBooks();
  queued.message("state", library(b));
  queued.click("excerpt-pick-0");
  assert.deepEqual(queued.click("book-excerpt-open"), { action: "books_select", id: a.shelf.id });
  queued.click("excerpt-pick-2");
  assert.deepEqual(queued.click("book-excerpt-open"), { action: "books_select", id: c.shelf.id });
  queued.message("state", library(a));
  checkExport(queued, later);
  queued.message("state", library(c));
  checkExport(queued, selected);
  assert.deepEqual(queued.click("book-excerpt-return"),
    { action: "books_locate", id: c.shelf.id, revision: c.current.revision, position: 1 });
  queued.message("state", library(a));
  checkExport(queued, later);

  reader.message("state", loaded(b, [earlier, later]));
  assert.equal(reader.click("book-export"), null);
  reader.click("excerpt-pick-0");
  assert.deepEqual(reader.click("book-excerpt-open"), { action: "books_select", id: a.shelf.id });
  const changed = loaded(a, [earlier]);
  changed.excerpts[0]!.matchesCurrent = false;
  reader.message("state", changed);
  assert.equal(reader.click("book-excerpt-return"), null);
  assert.equal(reader.click("book-export"), null);

  const app = openBooks();
  app.message("state", snapshot(a, [first, other]));
  checkExport(app, first);
  app.click("book-excerpt");
  app.message("state", snapshot(b, [first, other]));
  checkExport(app, other);
  app.message("state", snapshot(a, [first, other]));
  app.click("book-excerpt-next");
  checkExport(app, other);
  app.message("state", snapshot(b, [first, other]));
  app.message("state", snapshot(a, [first, other]));
  checkExport(app, first);
  app.message("state", snapshot(md, [first, other]));
  assert.equal(app.click("book-export"), null);
  assert.deepEqual(app.click("book-excerpt"), { action: "books_excerpt", revision: md.current.revision, position: 0, index: 2 });
  app.click("excerpt-pick-0");
  checkExport(app, first);
  app.click("book-excerpt-prev");
  checkExport(app, other);
  const saved = snapshot(md, [first, other, markdown]);
  app.message("state", saved);
  checkExport(app, markdown);
  const reopened = openBooks();
  reopened.message("state", JSON.parse(JSON.stringify(snapshot(md, [first, markdown, other]))));
  checkExport(reopened, markdown);
  reopened.message("state", snapshot(a, [first, markdown, other]));
  checkExport(reopened, first);
  reopened.message("state", { shelf: [], current: null, excerpts: [] });
  assert.equal(reopened.click("book-export"), null);
  assert.equal(reopened.message(format, { ...probe, passage: 1, note: "private note" }), null);
  for (const change of [
    { passage: "0" }, { passage: "9007199254740992" }, { passage: "9007199254740993" },
    { passage: "01" }, { passage: "1e1" }, { revision: "bad" },
    { text: "broken\udc00" }, { note: "private note" },
  ]) {
    assert.equal(reopened.message(format, { ...probe, ...change }), null);
  }
  const largest = reopened.message(format, { ...probe, passage: "9007199254740991" });
  assert.ok(typeof largest === "string" && largest.includes(" · passage 9007199254740991 · SHA-256 "));
  assert.ok(String(reopened.message(format, probe)).startsWith(probe.text + "\n"));
  assert.equal(reopened.message("drain"), null);
}

// A verified export and later page settings have independent outcomes.
{
  const changes: string[] = [];
  const books = openBooks(batch => changes.push(batch));
  const receipt = { status: "recovered", warning: "index_update_failed", sha256: "a".repeat(64),
    file: "Documents/books/excerpt-aaaaaaaaaaaa.md", bytes: 120 };
  const prior = JSON.stringify({ version: 1, size: 20, tone: "paper" });
  const value = JSON.stringify({ version: 1, size: 22, tone: "paper" });
  const load = (status: string, saved: string) => {
    changes.length = 0;
    books.message("state", { shelf: [a.shelf], current: a.current, receipt, status,
      viewPreferences: { version: 1, value: saved } });
    assert(changes.some(batch => batch.includes(status)), status);
  };
  load("Content verified. Original export unconfirmed.", prior);
  assert(changes.some(batch => batch.includes("book-receipt")));
  assert(!changes.some(batch => batch.includes("book-action-status")));
  const change = { action: "store_view_preferences", expected: prior, value };
  assert.deepEqual(books.click("book-larger"), change);
  load("Could not confirm view settings. Check the current settings.", prior);
  assert(changes.some(batch => batch.includes("book-action-status")));
  assert.deepEqual(books.click("book-larger"), change);
  load("View settings saved", value);
  assert(changes.some(batch => batch.includes("22 px")));
}

const unit = "第一行\r\n第二行 e\u0301 🙂";
const legacy = { ...first, title: '旧书 "原题" 🙂', chapter: "旧章", revision: "a".repeat(64),
  text: unit.repeat(Math.floor(512 * 1024 / Buffer.byteLength(unit)) + 1) };
const library = openBooks();
library.message("state", { shelf: [], current: null, excerpts: [legacy] });
assert.equal(checkExport(library, legacy), 524_417);
console.log("PASS Books export selection, pin on source return, reset on append or book switch, same-byte TXT/MD reload, refusal and 524417-byte Markdown");

// Reuse a row number while preserving the public ID. Removing B must not
// turn a late press on its former row into a selection or removal of C.
const last = publication("last.txt", "f", "1", "Last");
const complete = { shelf: [a.shelf, b.shelf, last.shelf], current: a.current };
for (const queued of [false, true]) {
  function refresh(app: ReturnType<typeof openBooks>, state: object) {
    if (queued) app.queue(state);
    else app.message("state", state);
  }
  const shelf = openBooks();
  shelf.message("state", complete);
  const oldB = shelf.node("book-pick-1");
  refresh(shelf, { ...complete, shelf: [a.shelf, last.shelf] });
  shelf.click("book-pick-1", oldB);
  assert.equal(shelf.click("book-select"), null);
  shelf.message("state", complete);
  assert.equal(shelf.click("book-select"), null);
  const newB = shelf.node("book-pick-1");
  assert.notEqual(newB, oldB);
  shelf.message("state", { ...complete, shelf: complete.shelf.map(entry => ({ ...entry })) });
  shelf.click("book-pick-1", newB);
  const openSecond = shelf.node("book-select");
  shelf.queue({ ...complete, current: { ...a.current } });
  assert.deepEqual(shelf.click("book-select", openSecond), { action: "books_select", id: b.shelf.id });
  shelf.message("state", { ...complete, current: b.current });
  shelf.click("book-remove");
  assert.deepEqual(shelf.click("book-remove-confirm"), { action: "books_remove", id: b.shelf.id });

  // The raw ID survives reinterpretation of the same bytes as Markdown.
  const formatChange = openBooks();
  formatChange.message("state", { ...complete, current: b.current });
  const txt = formatChange.node("book-pick-0");
  refresh(formatChange, { shelf: [md.shelf, b.shelf, last.shelf], current: b.current });
  formatChange.click("book-pick-0", txt);
  assert.equal(formatChange.click("book-select"), null);
  formatChange.click("book-pick-0");
  assert.deepEqual(formatChange.click("book-select"), { action: "books_select", id: md.shelf.id });

  const books = openBooks();
  books.message("state", complete);
  books.click("book-pick-1");
  const openB = books.node("book-select");
  if (queued) books.queue({ ...complete, shelf: [a.shelf, last.shelf] });
  else books.click("book-pick-2");
  assert.equal(books.click("book-select", openB), null);
  if (queued) books.click("book-pick-1");
  assert.deepEqual(books.click("book-select"), { action: "books_select", id: last.shelf.id });
}
console.log("PASS Books shelf and open button identity");

// A saved highlight is not a note receipt. Keep the edited note marked
// until the matching text comes back, even after an explicit Save.
{
  const changes: string[] = [];
  const books = openBooks(batch => changes.push(batch));
  const saved = "Passage annotations saved";
  const unsaved = "Earlier annotation saved. This note has unsaved edits.";
  const load = (note: string, status = saved) => books.message("state", {
    status, shelf: [a.shelf], current: { ...a.current, annotation: { highlight: true, note } },
  });
  load("");
  const status = books.node("book-status");
  const text = changes.flatMap(batch => JSON.parse(batch)).find(
    ([op, parent]) => op === "insert" && parent === status)[2];
  const wrote = (value: string) => changes.some(batch => JSON.parse(batch).some(
    ([op, id, content]: [string, number, string]) => op === "text" && id === text && content === value));
  assert(wrote(saved));
  books.click("book-edit-note");
  assert(!changes.some(batch => batch.includes("book-note-unsaved")));
  assert(!wrote(unsaved));
  changes.length = 0;
  books.editNote("Draft", 1);
  assert(wrote(unsaved), "Do not present a previous highlight as confirmation of the new draft");
  const label = books.node("book-note-unsaved");
  changes.length = 0;
  const removed = () => changes.some(batch => JSON.parse(batch).some(
    ([op, , child]: [string, number, number]) => op === "remove" && child === label));
  assert.deepEqual(books.click("book-save-note"), { action: "books_annotation",
    id: a.current.id, revision: a.current.revision, position: 0, expected: { highlight: true, note: "" },
    value: { highlight: true, note: "Draft" } });
  load("");
  assert(!removed());
  assert(!wrote(saved));
  load("", "Cannot update this book");
  assert(wrote("Cannot update this book"));
  load("");
  assert(wrote(unsaved));
  assert(!wrote(saved));
  load("Draft");
  assert(removed());
  assert(wrote(saved));
}

// A confirmed Save lets this editor keep typing. Only that submitted
// annotation can advance the expected value, never an unrelated update.
{
  const books = openBooks();
  const first = { highlight: false, note: "First" };
  const next = { highlight: false, note: "Second" };
  const load = (annotation: typeof first | null) =>
    books.message("state", { shelf: [a.shelf], current: { ...a.current, annotation } });
  const save = (expected: typeof first | null, value: typeof first | null) =>
    assert.deepEqual(books.click("book-save-note"), { action: "books_annotation",
      id: a.current.id, revision: a.current.revision, position: 0, expected, value });
  load(null);
  books.click("book-edit-note");
  const input = books.node("book-note-draft");
  books.editNote(first.note, 1);
  save(null, first);
  books.editNote(next.note, 2);
  load(first);
  assert.equal(books.node("book-note-draft"), input);
  save(first, next);
  load(next);
  books.editNote("", 3);
  save(next, null);
  load(null);
  books.editNote(first.note, 4);
  save(null, first);
  load(next);
  assert.equal(books.click("book-save-note"), null, "A different annotation must block this draft");
}

// A matching note on another passage cannot confirm this Save. Returning
// after a conflict must not authorize the outstanding draft either.
for (const position of [0, 1]) {
  const books = openBooks();
  const submitted = { highlight: true, note: "Submitted" };
  const load = (position: number, annotation: typeof submitted) => books.message("state", {
    shelf: [{ ...a.shelf, passages: 2 }], current: { ...a.current, passages: 2, position, annotation },
  });
  const before = { highlight: true, note: "" };
  load(0, before);
  books.click("book-edit-note");
  books.editNote(submitted.note, 1);
  assert.deepEqual(books.click("book-save-note"), { action: "books_annotation",
    id: a.current.id, revision: a.current.revision, position: 0, expected: before, value: submitted });
  books.editNote("Still typing", 2);
  load(position, position === 1 ? submitted : { ...submitted, highlight: false });
  assert.equal(books.click("book-save-note"), null);
  load(0, submitted);
  assert.equal(books.click("book-save-note"), null, "A late confirmation must not revive the prior request");
}

// Quotes count once in a draft but twice in the opaque JSON slot.
{
  const changes: string[] = [];
  const books = openBooks(batch => changes.push(batch));
  const annotation = { highlight: true, note: "Before" };
  books.message("state", { shelf: [a.shelf], current: { ...a.current, annotation } });
  books.click("book-edit-note");
  const draft = books.node("book-note-draft");
  books.editNote('"'.repeat(4096), 1);
  assert.ok(books.click("book-save-note") === null, "An oversized JSON slot must not reach the host");
  assert(changes.some(batch => batch.includes("Shorten this note")), "Explain the storage limit");
  assert.equal(books.node("book-note-draft"), draft);
  books.editNote("Revised", 2);
  assert.deepEqual(books.click("book-save-note"), { action: "books_annotation",
    id: a.current.id, revision: a.current.revision, position: 0, expected: annotation,
    value: { highlight: true, note: "Revised" } });
}

// Changing true to false adds a byte. An oversized highlight toggle
// must explain the rejection even when the note editor is closed.
{
  const changes: string[] = [];
  const books = openBooks(batch => changes.push(batch));
  const header = Buffer.byteLength(JSON.stringify({highlight: true, note: ""}));
  const note = '"'.repeat(4096 - header) + "x".repeat(header);
  const load = (position: number, text: string, status = "Passage annotations saved") => books.message("state", {
    status, shelf: [{ ...a.shelf, passages: 2 }],
    current: { ...a.current, passages: 2, position, annotation: { highlight: true, note: text } },
  });
  load(0, note);
  assert.equal(books.click("book-highlight"), null);
  assert(changes.some(batch => batch.includes("Shorten this note")), "Explain rejected highlight toggles");
  assert(changes.some(batch => batch.includes("Annotation not saved")), "Replace the last success status");
  changes.length = 0;
  load(0, note, "Bookmark added");
  assert(changes.some(batch => batch.includes("Bookmark added")), "Allow the next host status");
  assert.equal(books.click("book-highlight"), null);
  changes.length = 0;
  load(1, note, "Bookmark added");
  load(0, note);
  assert(!changes.some(batch => batch.includes("book-note-error")), "No stale warning after switching pages");
  load(0, note.slice(1));
  assert.deepEqual(books.click("book-highlight"), { action: "books_annotation",
    id: a.current.id, revision: a.current.revision, position: 0,
    expected: { highlight: true, note: note.slice(1) }, value: { highlight: false, note: note.slice(1) } });
}

// Reverting an oversized edit to the saved text clears its warning without another write.
{
  const attached = new Set<number>();
  const books = openBooks(batch => {
    for (const [op, , child] of JSON.parse(batch)) {
      if (op === "insert") attached.add(child);
      if (op === "remove") attached.delete(child);
    }
  });
  const annotation = { highlight: true, note: "Saved text" };
  books.message("state", { shelf: [a.shelf], current: { ...a.current, annotation } });
  books.click("book-edit-note");
  books.editNote("🙂".repeat(1025), 1);
  assert.equal(books.click("book-save-note"), null);
  const warning = books.node("book-note-error");
  assert(attached.has(warning));
  books.editNote(annotation.note, 2);
  assert.equal(books.click("book-save-note"), null);
  assert(!attached.has(books.node("book-note-error")), "Corrected note still reports a size error");
}

// An unhighlighted note clears to a null slot. Repeating Save after
// confirmation is a no-op, but the old editor cannot overwrite a new note.
{
  const changes: string[] = [];
  const books = openBooks(batch => changes.push(batch));
  const before = { highlight: false, note: "Remove this" };
  const load = (annotation: typeof before | null) =>
    books.message("state", { shelf: [a.shelf], current: { ...a.current, annotation } });
  load(before);
  books.click("book-edit-note");
  books.editNote("", 1);
  assert.deepEqual(books.click("book-save-note"), { action: "books_annotation",
    id: a.current.id, revision: a.current.revision, position: 0, expected: before, value: null });
  load(null);
  changes.length = 0;
  assert.equal(books.click("book-save-note"), null);
  assert(!changes.some(batch => batch.includes("book-note-error")), "Confirmed deletion reported a conflict");
  books.click("book-edit-note");
  assert.equal(books.click("book-save-note"), null, "An empty note must not write another null slot");
  load({ highlight: false, note: "New note" });
  changes.length = 0;
  assert.equal(books.click("book-save-note"), null);
  assert(changes.some(batch => batch.includes("book-note-error")), "Newer notes still require reopening");
}

// A rejected save retains the draft. A confirmed removal must retire it,
// even when importing the same file returns to the same opening passage.
for (const keepFirst of [false, true]) {
  const changes: string[] = [];
  const books = openBooks(batch => changes.push(batch));
  const first = { ...a.current, annotation: null };
  const second = { ...b.current, annotation: null };
  const remaining = keepFirst ? [a.shelf] : [];
  const opened = { shelf: [...remaining, b.shelf], current: second };
  books.message("state", opened);
  books.click("book-edit-note");
  books.editNote("x".repeat(4097), 1);
  assert.equal(books.click("book-save-note"), null);
  assert(changes.some(batch => batch.includes("book-note-error")));
  books.editNote("Notes for B", 2);
  const save = { action: "books_annotation", id: second.id, revision: second.revision,
    position: 0, expected: null, value: { highlight: false, note: "Notes for B" } };
  assert.deepEqual(books.click("book-save-note"), save);
  books.message("state", { ...opened, status: "Could not save changes." });
  assert.deepEqual(books.click("book-save-note"), save);
  books.editNote("x".repeat(4097), 3);
  books.click("book-save-note");
  books.editNote("Unsent draft", 4);
  books.click("book-remove");
  assert.deepEqual(books.click("book-remove-confirm"), { action: "books_remove", id: second.id });
  changes.length = 0;
  books.message("state", { shelf: remaining, current: keepFirst ? first : null, available: [b.shelf.name] });
  assert(!changes.some(batch => batch.includes("book-note-error")), "No error on another book");
  assert.deepEqual(books.click("book-import"), { action: "books_import", path: b.shelf.name });
  changes.length = 0;
  books.message("state", opened);
  assert.equal(books.click("book-save-note"), null, "Reimport must not accept the removed draft");
  assert(!changes.some(batch => batch.includes("book-note-draft")));
}

// The library keeps all excerpts across a book switch. The old C row must
// not override B's preferred quotation. Fresh clicks still use host indices.
for (const mismatch of [null, false]) {
  const app = openBooks();
  // Equal snapshots may have the same digest but retain distinct host indices.
  const repeated = { ...last.excerpt, key: "2".repeat(64) };
  const saved = [first, other, { ...repeated, index: 29 }, { ...repeated, index: 37 }];
  const state = (current: typeof a.current) => ({
    ...complete, current, excerpts: saved.map(note => ({
      ...note, matchesCurrent: note.revision === current.revision ? true : mismatch,
    })),
  });
  app.message("state", state(a.current));
  const oldC = app.node("excerpt-pick-2");
  app.message("state", state(b.current));
  app.click("excerpt-pick-2", oldC);
  assert.deepEqual(app.click("book-export"), { action: "books_export", index: other.index });
  const newC = app.node("excerpt-pick-2");
  app.message("state", state(b.current));
  app.click("excerpt-pick-2", newC);
  assert.deepEqual(app.click("book-export"), { action: "books_export", index: 29 });
  app.click("excerpt-pick-3");
  assert.deepEqual(app.click("book-export"), { action: "books_export", index: 37 });
}
console.log("PASS Books excerpt row publication");

// The picker must stay open when the file named on the pressed row is gone.
for (const queued of [false, true]) {
  const picker = openBooks();
  picker.message("state", { shelf: [], available: ["a.txt", "b.txt", "c.txt"] });
  picker.click("book-browse");
  const prior = picker.node("book-source-pick-1");
  const updated = { shelf: [], available: ["a.txt", "c.txt"] };
  if (queued) picker.queue(updated);
  else picker.message("state", updated);
  picker.click("book-source-pick-1", prior);
  assert.equal(picker.click("book-import"), null);
  const live = picker.node("book-source-pick-1");
  picker.message("state", { ...updated, available: [...updated.available] });
  picker.click("book-source-pick-1", live);
  assert.deepEqual(picker.click("book-import"), { action: "books_import", path: "c.txt" });
}
console.log("PASS Home source row identity");

// File navigation and a refreshed Home scan can both replace the candidate.
for (const change of ["next", "withdraw"] as const) {
  const app = openBooks();
  app.message("state", { shelf: [], available: ["a.txt", "b.txt"] });
  const importA = app.node("book-import");
  if (change === "next") app.click("book-file-next");
  else app.queue({ shelf: [], available: ["b.txt"] });
  assert.equal(app.click("book-import", importA), null);
  const importB = app.node("book-import");
  app.queue({ shelf: [], available: ["b.txt", "c.txt"] });
  assert.deepEqual(app.click("book-import", importB), { action: "books_import", path: "b.txt" });
}
const busy = openBooks();
const path = "Imports/a.epub";
const candidateVersion = "00000000-0000-4000-8000-000000000001";
const offer = { shelf: [], available: [path], epubVersions: { [path]: candidateVersion } };
busy.message("state", offer);
const importButton = busy.node("book-import");
busy.queue({ ...offer, epubImportBusy: true });
assert.equal(busy.click("book-import", importButton), null);
busy.message("state", offer);
assert.deepEqual(busy.click("book-import"), { action: "books_import", path, candidateVersion });
console.log("PASS Import follows the displayed path and current availability");

// At capacity, removing an orphan must target the confirmed occurrence even
// when its neighbour has identical contents. An old host offers no deletion.
{
  const changes: string[] = [];
  const view = openBooks(raw => changes.push(raw));
  const key = "a".repeat(64);
  const entries = Array.from({length:500}, (_, index) => ({...first, key, index}));
  view.message("state", {shelf:[b.shelf], current:b.current, excerpts:entries});
  assert(changes.some(batch => batch.includes("Excerpt limit reached")));
  assert.equal(view.click("book-excerpt", view.node("book-excerpt")), null);
  const library = {shelf:[], current:null, excerpts:entries};
  view.message("state", library);
  assert(!changes.some(batch => batch.includes("book-excerpt-remove")));
  const available = {...library, excerptRemoval:{epoch:"A", boardRequiresSource:true}};
  const neighbour = openBooks();
  neighbour.message("state", available);
  neighbour.click("book-excerpt-prev");
  assert.equal(neighbour.click("book-excerpt-remove"), null);
  const middle = "book-excerpt-remove-confirm-498";
  assert.deepEqual(neighbour.click(middle, neighbour.node(middle)), {action:"books_remove_excerpt", index:498, key, epoch:"A"});
  view.message("state", available);
  assert.equal(view.click("book-excerpt-remove"), null);
  const end = "book-excerpt-remove-confirm-499";
  const former = view.node(end);
  assert(changes.some(batch => batch.includes("Board loses access")));
  view.click("book-excerpt-prev");
  assert.equal(view.click(end, former), null);
  view.click("book-excerpt-next");
  view.click("book-excerpt-remove");
  const again = view.node(end);
  assert.notEqual(again, former);
  assert.equal(view.click(end, former), null);
  assert.equal(view.click("book-excerpt-remove-cancel"), null);
  assert.equal(view.click(end, again), null);

  view.click("book-excerpt-remove");
  const staleEpoch = view.node(end);
  view.queue({...available, excerptRemoval:{...available.excerptRemoval, epoch:"A2"}});
  assert.equal(view.click(end, staleEpoch), null);
  view.message("state", available);
  view.click("book-excerpt-remove");
  const prior = view.node(end);
  const restored = {...library, excerptRemoval:{epoch:"B"}};
  view.queue(restored);
  assert.equal(view.click(end, prior), null);
  changes.length = 0;
  view.click("book-excerpt-remove");
  assert(changes.some(batch => batch.includes("Copies already shared with Board stay")));
  assert(!changes.some(batch => batch.includes("Board loses access")));
  const live = view.node(end);
  view.queue({...restored, excerpts:entries.map(note => ({...note}))});
  assert.deepEqual(view.click(end, live), {action:"books_remove_excerpt", index:499, key, epoch:"B"});
  assert.equal(view.click(end, live), null);
  view.message("state", {shelf:[b.shelf], current:b.current, excerpts:entries.slice(0, 499),
    excerptRemoval:{epoch:"C"}});
  assert.deepEqual(view.click("book-excerpt"), {action:"books_excerpt", revision:b.current.revision, position:0, index:499});
}
