// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
// Check the Web Books projection and the real compiled Books surface separately
// from browser storage, file picker and renderer acceptance.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const source = readFileSync("platforms/web/cavetto-foundation.js", "utf8");
function section(start: string, end: string) {
  const from = source.indexOf(start);
  const to = source.indexOf(end, from);
  assert.ok(from >= 0 && to > from, start);
  return source.slice(from, to);
}
const epub = "Imports/Unread.EPUB";
const supported = ["Imports/Plain.txt", "Imports/Markup.md", "Imports/Long.markdown", "Imports/Page.htm", "Imports/Other.html"];
const existing = {
  id: "a".repeat(16), revision: "a".repeat(64), context: "b".repeat(64),
  name: "Imports/Already Shelved.epub", title: "Previously saved book",
  passages: ["An earlier passage", "The existing passage"], chapters: [[0, "The chapter"]],
};
const books = { shelf: [existing], current: existing.id, positions: { [existing.id]: 1 },
  bookmarks: {}, annotations: {}, excerpts: [], status: "", receipt: null };
const paths = [epub, ...supported, existing.name];
const scans: unknown[] = [];
let reads = 0;
let writes = 0;
const host = vm.runInNewContext(`(() => {
  ${section("  const BOOK_IMPORT_EXT", "  function defaultHome(")}
  ${section("function chapterAt(", "async function exportData(")}
  ${section("  async function chooseFile(", "  // Only the standalone site")}
  ${section("  function bookPayload(", "  async function previousBooks(")}
  ${section("  async function applyBooks(", "  async function applyVideos(")}
  return { checkedBooks, applyBooks };
})()`, {
  IMAGE_EXT: [], VIDEO_EXTENSIONS: [], CAPTION_EXTENSIONS: [], resources: {},
  BOOK_LIMIT: 32 * 1024 * 1024, BOOK_INDEX_LIMIT: 1024, indexes: { books: "books.json" },
  recentImport: undefined, validMediaIndex: () => true,
  vms: { 6: { fitsMailbox: () => true } }, stateMessage: (payload: unknown) => payload,
  library: {
    async scanHome(extensions: string[], _limit: number, options: { namesOnly?: boolean } = {}) {
      scans.push({ extensions: [...extensions], namesOnly: options.namesOnly ?? false });
      return paths.filter(path => extensions.includes(path.split(".").at(-1)!.toLowerCase()));
    },
    async readHome() { reads++; assert.fail("Unsupported EPUB must not be read"); },
    async compareAndStore() { writes++; assert.fail("Unsupported EPUB must not alter the index"); },
    async store() { writes++; assert.fail("Unsupported EPUB must not be stored"); },
    async writeHome() { writes++; assert.fail("Unsupported EPUB must not alter Home"); },
  },
});
const original = structuredClone(books);
const browser = await host.checkedBooks(books);
assert.deepEqual([...browser.available], [...paths].sort());
assert.deepEqual(scans.splice(0), [
  { extensions: ["txt", "md", "markdown", "htm", "html"], namesOnly: false },
  { extensions: ["epub"], namesOnly: true },
]);
assert.equal(browser.current.text, "The existing passage");
assert.equal(browser.current.position, 1);

const { file, source: bundle } = debugBundle("books");
function open(payload: Record<string, unknown>) {
  const changes: unknown[][] = [];
  const ctx = vm.createContext({
    console, performance, queueMicrotask, setTimeout, clearTimeout,
    cavettoEmit: (raw: string) => changes.push(...JSON.parse(raw)),
  });
  vm.runInContext(bundle, ctx, { filename: file });
  ctx.__cavettoReceive({ type: "state", value: payload });
  ctx.__cavettoTick();
  const node = (publicId: string) => changes.find(op => op[0] === "attr" && op[2] === "id" && op[3] === publicId)?.[1];
  const hasText = (text: string) => changes.some(op => (op[0] === "text" && op[2] === text)
    || (op[0] === "create" && op[2] === "text" && op[4] === text));
  const disabled = (publicId: string) => changes.some(op =>
    op[0] === "attr" && op[1] === node(publicId) && op[2] === "disabled" && op[3] === true);
  const click = (publicId: string) => {
    ctx.__cavettoDispatchEvent({ publicId, eventType: "click" });
    ctx.__cavettoTick();
    return JSON.parse(ctx.__cavettoReceive({ type: "drain" }));
  };
  const name = (publicId: string) => changes.find(op =>
    op[0] === "attr" && op[1] === node(publicId) && op[2] === "name")?.[3];
  return { node, hasText, disabled, click, name };
}

const web = open({ ...browser, recentImport: epub });
assert.ok(web.hasText(epub), "the Home file must remain visible");
assert.ok(web.hasText("The existing passage") && web.hasText("Books · 1"));
assert.ok(web.node("book-import-unavailable"), "unsupported candidate must explain the limit");
assert.ok(web.disabled("book-import"), "unsupported candidate must not offer an active import");
assert.equal(web.click("book-import"), null);
assert.equal(web.click("book-file-next"), null, "browsing must not import or change the current book");
assert.deepEqual(web.click("book-import"), { action: "books_import", path: [...supported].sort()[0] });
await assert.rejects(host.applyBooks(books, { action: "books_import", path: epub }), /EPUB import is unavailable/);
assert.deepEqual(scans, [], "a direct EPUB request must be rejected before any candidate scan");
assert.equal(reads, 0);
assert.equal(writes, 0);
assert.deepEqual(books, original);
for (const path of supported) {
  const app = open({ ...browser, available: [path] });
  assert.ok(!app.disabled("book-import") && !app.node("book-import-unavailable"), path);
  assert.deepEqual(app.click("book-import"), { action: "books_import", path });
}
const { importFormats: _browserFormats, ...native } = browser;
const nativeApp = open({ ...native, available: [epub] });
assert.ok(!nativeApp.disabled("book-import") && !nativeApp.node("book-import-unavailable"));
assert.deepEqual(nativeApp.click("book-import"), { action: "books_import", path: epub });

// A missing reading copy can leave the shelf without a current book.
// Distinguish equal titles before asking the reader to choose a file.
const shared = "Travel journal";
const first = { ...browser.shelf[0], name: "North.epub", title: shared };
const second = { ...first, id: "c".repeat(16), name: "South.html", context: "d".repeat(64), revision: "c".repeat(64) };
const distinct = { ...first, id: "e".repeat(16), name: "Other.md", title: "Other notes",
  revision: "e".repeat(64), context: "f".repeat(64) };
for (const shelf of [[first, second, distinct], [second, first, distinct]]) {
  const choice = open({ ...browser, shelf, current: null });
  assert.equal(choice.name("book-pick-2"), distinct.title);
  for (const book of [first, second]) {
    const label = book.name + " · " + shared;
    assert.equal(choice.name("book-pick-" + shelf.indexOf(book)), label);
    assert(choice.hasText(label));
  }
  assert.equal(choice.click("book-pick-" + shelf.indexOf(second)), null);
  assert.deepEqual(choice.click("book-select"), { action: "books_select", id: second.id });
}

console.log("WEB_BOOK_IMPORT_FORMATS_OK");
