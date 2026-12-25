// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { source, file } = debugBundle("books");
function openBooks() {
  const app = vm.createContext({ console, setTimeout, clearTimeout, queueMicrotask, cavettoEmit() {} });
  vm.runInContext(source, app, { filename: file });
  const { __cavettoReceive: receive, __cavettoTick: tick, __cavettoDispatchEvent: dispatch } = app;
  function message(type: string, value?: unknown): unknown {
    const result: unknown = JSON.parse(receive({ type, value }));
    tick();
    return result;
  }
  function click(publicId: string) {
    dispatch({ publicId, eventType: "click" });
    tick();
    return message("drain");
  }
  return { message, click };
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

const unit = "第一行\r\n第二行 e\u0301 🙂";
const legacy = { ...first, title: '旧书 "原题" 🙂', chapter: "旧章", revision: "a".repeat(64),
  text: unit.repeat(Math.floor(512 * 1024 / Buffer.byteLength(unit)) + 1) };
const library = openBooks();
library.message("state", { shelf: [], current: null, excerpts: [legacy] });
assert.equal(checkExport(library, legacy), 524_417);
console.log("PASS Books export selection, pin on source return, reset on append or book switch, same-byte TXT/MD reload, refusal and 524417-byte Markdown");
