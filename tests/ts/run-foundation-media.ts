/**
 * Drive the compiled Foundation controls through their public event and state
 * hooks. Host persistence, image conversion and playback need separate tests.
 * Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/product/features/FTR-ECO-003-article-save.md
 */
import assert from "node:assert/strict";
import { debugBundle } from "./foundation-bundle.js";
import vm from "node:vm";
import { themes } from "../../packages/ui-kit/tokens.js";

interface AppContext {
  __cavettoReceive?: (message: { type: string; value?: unknown; theme?: string }) => string;
  __cavettoDispatchEvent?: (event: { publicId: string; targetNodeId?: number | undefined; eventType: string; value?: string; inputEpoch?: number }) => void;
  __cavettoTick?: () => void;
}

function open(app: "images" | "books" | "video" | "feed-reader" | "staging-board") {
  const { file, source } = debugBundle(app);
  const batches: string[] = [];
  const warnings: string[] = [];
  const ctx: AppContext & Record<string, unknown> = {
    console: { ...console, warn: (...args: unknown[]) => warnings.push(args.join(" ")) },
    setTimeout, clearTimeout, queueMicrotask,
    cavettoEmit: (batch: string) => batches.push(batch),
  };
  vm.runInNewContext(source, ctx, { filename: file });
  const { __cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick } = ctx;
  assert.ok(receive && dispatch && tick, app + " missing public controls");
  return {
    clean() {
      assert.deepEqual(warnings, [], app + " should respect Solid tracking scopes");
    },
    async appearance(theme: "light" | "dark") {
      batches.length = 0;
      receive({ type: "appearance", theme });
      await tick();
      assert.equal(JSON.parse(receive({ type: "drain" })), null);
    },
    async message(type: string, value: unknown) {
      const reply = JSON.parse(receive({type, value}));
      await tick();
      return reply as unknown;
    },
    async search(publicId: string, value: string, inputEpoch: number, expected: unknown = null, targetNodeId?: number) {
      batches.length = 0;
      dispatch({ publicId, eventType: "input", value, inputEpoch, targetNodeId });
      await tick();
      assert.deepEqual(JSON.parse(receive({ type: "drain" })), expected);
    },
    queueState(value: unknown) {
      receive({ type: "state", value });
    },
    queueClick(publicId: string) {
      dispatch({ publicId, eventType: "click" });
    },
    async load(value: unknown) {
      batches.length = 0;
      receive({ type: "state", value });
      await tick();
    },
    handle(publicId: string) {
      const op = batches.flatMap(batch => JSON.parse(batch) as unknown[][])
        .find(entry => entry[0] === "attr" && entry[2] === "id" && entry[3] === publicId);
      assert.equal(typeof op?.[1], "number", publicId);
      return Number(op?.[1]);
    },
    async click(publicId: string, expected: unknown = null, targetNodeId?: number) {
      batches.length = 0;
      dispatch({ publicId, eventType: "click", targetNodeId });
      await tick();
      assert.deepEqual(JSON.parse(receive({ type: "drain" })), expected, publicId);
    },
    checkTransportLayout() {
      // PaintedVideo::transport accepts a clock or subtitle tick only when
      // the painted controls precede the changing details in the same panel.
      const ops: unknown[][] = batches.flatMap(batch => {
        const decoded: unknown = JSON.parse(batch);
        assert.ok(Array.isArray(decoded) && decoded.every(Array.isArray));
        return decoded;
      });
      const id = (name: string) => {
        const node = ops.find(op => op[0] === "attr" && op[2] === "id" && op[3] === name)?.[1];
        assert.equal(typeof node, "number", name);
        return node;
      };
      const inserted = ops.filter(op => op[0] === "insert");
      const parent = (child: unknown) => inserted.find(op => op[2] === child)?.[1];
      const row = id("video-transport");
      const details = id("video-details");
      // The default desktop has room below the picture for three lines
      // of captions only when the clock can share their row.
      assert.ok(ops.some(op => op[0] === "create" && op[1] === details && op[3] === "row"));
      assert.ok(ops.some(op => op[0] === "attr" && op[1] === details && op[2] === "flexWrap" && op[3] === true));
      const owner = parent(row);
      assert.equal(typeof owner, "number");
      const children = inserted.filter(op => op[1] === owner).map(op => op[2]);
      assert.equal(children[children.indexOf(row) + 1], details);
      assert.equal(parent(id("video-pause")), row);
      for (const name of ["video-position", "video-caption-text", "video-output"]) {
        assert.equal(parent(id(name)), details, name);
      }
    },
    rendered(value: string) {
      assert.ok(batches.some(batch => batch.includes(value)), "Expected a Scene mutation for " + value);
    },
  };
}

async function verifyPassages() {
  const reader = open("feed-reader");
  const a = { id: "a", title: "No result in the title", pages: ["Café at the quay"] };
  const b = { id: "b", title: "South", pages: ["Arrival", "山 · Café · café", "Rain starts"] };
  const c = { id: "c", title: "North", pages: ["Wind", "河 · Cafe", "\u0301 by the sea"] };
  const load = (articles: typeof a[], revision = 1) =>
    reader.load({ articles, trackProgress: true, feed: { source: "local", revision } });
  await load([a, b, c]);
  await reader.click("article-find");
  reader.rendered("Search article text");
  await reader.search("passage-search", "TITLE", 1);
  reader.rendered("No matches");
  await reader.click("passage-next");
  await reader.search("passage-search", "  CAFE\u0301 ", 2);
  reader.rendered("Matches · 3");
  await reader.click("collect", { action: "collect", id: "a" });
  await reader.click("passage-next", { action: "read_progress", id: "b", page: 1 });
  reader.rendered("山 · Café · café");
  await reader.click("collect", { action: "collect", id: "b" });
  await reader.click("passage-prev", { action: "read_progress", id: "a", page: 0 });
  await reader.click("passage-prev", { action: "read_progress", id: "c", page: 1 });
  await reader.search("passage-search", "Café by the sea", 3);
  reader.rendered("Matches · 1");
  await reader.click("passage-next");
  await reader.search("passage-search", "arrival山", 4);
  await reader.click("passage-next", { action: "read_progress", id: "b", page: 0 });
  await reader.click("passage-clear");
  await reader.click("passage-prev");
  await reader.click("collect", { action: "collect", id: "b" });
  await reader.search("passage-search", "Rain", 5);
  await load([b, a, c]);
  await reader.click("passage-next", { action: "read_progress", id: "b", page: 2 });
  await load([c], 2);
  await reader.click("passage-next");
  await reader.click("article-find");
  await reader.search("passage-search", "河", 6);
  await reader.click("passage-next", { action: "read_progress", id: "c", page: 1 });
  await reader.click("article-find");
  await reader.click("passage-prev");
  reader.clean();
}

async function verifyPassageSource() {
  const reader = open("feed-reader");
  const source = (revision: number, second: string) => ({
    articles: ["harbor", second].map(id => ({ id, title: id, pages: [id] })),
    trackProgress: true, feed: { source: "local", revision },
  });
  await reader.load(source(1, "river"));
  const field = reader.handle("passage-search");
  await reader.search("passage-search", "river", 1, null, field);
  await reader.load(source(2, "river"));
  await reader.click("passage-next", { action: "read_progress", id: "river", page: 0 });
  await reader.search("passage-search", "harbor", 2, null, field);
  await reader.click("passage-next", { action: "read_progress", id: "harbor", page: 0 });
  // A different feed can still contain the same visible article.
  reader.queueState(source(3, "lake"));
  await reader.search("passage-search", "lake", 3, null, field);
  await reader.click("passage-next");
  await reader.search("passage-search", "lake", 4, null, field);
  await reader.click("passage-next");
  await reader.search("passage-search", "lake", 5);
  await reader.click("passage-next", { action: "read_progress", id: "lake", page: 0 });
  reader.clean();
}

async function verifyReading() {
  const entries = Array.from({ length: 7 }, (_, index) => ({
    id: String(index),
    title: index === 5 ? "远山 / Mountains Café" : "Title " + index,
    pages: ["Body " + index, "Page " + index],
  }));
  const reader = open("feed-reader");
  await reader.load({ articles: [], trackProgress: true });
  await reader.click("collect");
  await reader.load({ articles: entries, trackProgress: true });
  await reader.click("article-pick-1");
  await reader.click("article-titles");
  reader.rendered("Search article titles");
  reader.rendered(themes.dark.foreground);
  reader.rendered(themes.dark.input);
  await reader.click("article-later");
  reader.rendered("远山 / Mountains Café");
  await reader.click("article-earlier");
  await reader.search("article-search", "Missing", 2);
  reader.rendered("No matches");
  await reader.search("article-search", "山 / mountains cafe\u0301", 3);
  reader.rendered("Matches · 1");
  // A late edit cannot replace the latest controlled value or change the reading position.
  await reader.search("article-search", "Title", 2);
  await reader.click("article-pick-1");
  await reader.click("collect", { action: "collect", id: "0" });
  await reader.click("article-pick-5", { action: "read_progress", id: "5", page: 0 });
  reader.rendered("Body 5");
  await reader.click("article-page-prev");
  await reader.click("article-page", { action: "read_progress", id: "5", page: 1 });
  await reader.click("article-page");
  await reader.click("article-larger");
  reader.rendered("20 px");
  await reader.appearance("light");
  reader.rendered("#18181B");
  reader.rendered(themes.light.foreground);
  reader.rendered(themes.light.input);
  await reader.appearance("dark");
  reader.rendered("#FAFAFA");
  reader.rendered(themes.dark.foreground);
  reader.rendered(themes.dark.input);
  await reader.click("article-clear");
  await reader.click("article-titles");
  await reader.click("article-pick-4");
  await reader.load({ articles: entries.toReversed(), trackProgress: true });
  await reader.click("collect", { action: "collect", id: "5" });
  await reader.load({ articles: entries.toReversed(), trackProgress: true, collectBlocked: true });
  reader.rendered("Article sharing is off. Review access in Apps.");
  await reader.click("collect");
  await reader.load({ articles: entries.toReversed(), trackProgress: true, collectBlocked: true, boardStorageDenied: true });
  reader.rendered("Board storage access is unavailable. You can still read articles.");
  await reader.click("collect");
  await reader.load({ articles: entries.toReversed(), trackProgress: true, collectBlocked: false });
  await reader.click("collect", { action: "collect", id: "5" });
  await reader.click("article-page-prev", { action: "read_progress", id: "5", page: 0 });
  reader.clean();

  const board = open("staging-board");
  await board.load({ items: entries });
  await board.click("board-titles");
  board.rendered("Search collected titles");
  await board.search("board-search", "  mountains  ", 1);
  board.rendered("Matches · 1");
  await board.click("board-pick-5");
  await board.click("save-as", { action: "save_as", id: "5" });
  await board.load({ items: entries, saveBlocked: true });
  board.rendered("Saving requires both connections. Review Reader to Board and Board to Files in Apps.");
  await board.click("save-as");
  await board.load({ items: entries, saveBlocked: false });
  await board.click("save-as", { action: "save_as", id: "5" });
  await board.search("board-search", "Title", 2);
  await board.click("board-remove", { action: "remove", id: "5" });
  await board.load({ items: [], unavailable: true });
  await board.click("save-as");
  await board.click("board-pick-0");
  await board.click("board-remove");
  await board.load({ items: [], unavailable: true, storageDenied: true });
  board.rendered("Board storage access is unavailable. Saved articles have not been removed.");
  await board.click("board-retry");
  await board.click("save-as");
  await board.load({ items: [], unavailable: true });
  await board.click("board-retry", { action: "retry_board" });
  board.clean();
}

async function verifyCandidateRemoval(kind: "image" | "video") {
  const app = open(kind === "image" ? "images" : "video");
  const ext = kind === "image" ? ".png" : ".mp4";
  const a = { id: "a", name: "a" + ext };
  const b = "b" + ext;
  const c = "c" + ext;
  const state = kind === "image"
    ? { items: [{ ...a, edits: { brightness: 0 }, tags: [] }], selected: a.id }
    : { playlist: [a], current: a.id, position: 0, playing: false };
  const load = (available: string[], recentImport?: string) => app.load({ ...state, available, recentImport });
  const remove = kind + "-remove";
  const confirm = remove + "-confirm";
  const ask = async () => {
    await app.click(remove);
    app.rendered(confirm);
  };

  await load([a.name, b, c], b);
  await ask();
  await app.click(kind + "-file-next");
  app.rendered(c);
  await app.click(kind + "-file-prev");
  app.rendered(b);
  await app.click(confirm);

  await ask();
  await app.click(kind + "-browse");
  await app.click(kind + "-source-pick-1");
  app.rendered(c);
  await app.click(confirm);

  await ask();
  await app.click(kind + "-latest");
  app.rendered(b);
  await app.click(confirm);

  await ask();
  await load([a.name, c]);
  app.rendered(c);
  await app.click(confirm);
  await ask();
  await load([a.name]);
  await load([a.name, c]);
  await app.click(confirm);

  // Reordering and refreshing the same suggested path keeps a fresh prompt.
  await ask();
  await load([a.name, c]);
  await load([b, c, a.name], c);
  await app.click(confirm, { action: kind === "image" ? "images_remove" : "video_remove", id: a.id });
  await app.click(confirm);

  // A failed attempt keeps the chosen path while it is still available.
  const add = (path: string) => app.click(kind + "-import",
    { action: kind === "image" ? "images_import" : "video_import", path });
  await app.click(kind + "-file-prev");
  await add(b);
  await load([a.name, c, b], c);
  await add(b);
  await load([a.name, c], c);
  await load([a.name, b, c], c);
  await add(c);
  app.clean();
}

async function verifyImages() {
  const images = open("images");
  const available = ["a.jpg", "b.png", "c.png"];
  const a = {
    id: "a", name: "a.jpg", meta: "2 × 2", edits: { brightness: 0 },
    hidden: false, favorite: false, tags: [], labels: "",
  };
  const b = { ...a, id: "b", name: "b.png" };
  // The native host still owns consent, camera access and the destination.
  await images.load({ items: [], available: [], cameraAvailable: true });
  images.rendered("Take photo");
  await images.click("image-camera", { action: "images_capture" });
  await images.load({ items: [], available: [], status: "Photo saved in Pictures" });
  images.rendered("Photo saved in Pictures");
  await images.click("image-import");
  await images.load({ items: [], available });
  await images.click("image-file-next");
  images.rendered("b.png");
  await images.click("image-import", { action: "images_import", path: b.name });
  await images.load({ items: [b], selected: b.id, available });
  await images.click("image-import", { action: "images_import", path: a.name });
  await images.load({ items: [b, a], selected: a.id, available });
  await images.click("image-next", { action: "images_select", id: b.id });
  const preview = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
  await images.load({ items: [{ ...b, preview }, a], selected: b.id, available });
  images.rendered(preview);
  const edit = (value: string) => ({ action: "images_edit", id: b.id, edit: value });
  await images.click("image-brighter", edit("brightness_up"));
  await images.click("image-darker", edit("brightness_down"));
  await images.click("image-hidden", edit("hidden"));
  await images.load({ items: [{ ...b, hidden: true }, a], selected: b.id, available });
  await images.click("image-export", { action: "images_export", id: a.id });
  await images.click("image-hidden-library");
  images.rendered("b.png");
  await images.click("image-hidden", edit("hidden"));
  await images.click("image-remove");
  images.rendered("b.png");
  await images.click("image-remove-confirm", { action: "images_remove", id: b.id });
  await images.load({ items: [a], selected: a.id, available });
  await images.click("image-hidden-library");
  await images.click("image-export", { action: "images_export", id: a.id });
  const receipt = { status: "saved", file: "Documents/images/image-0123456789abcdef.png", bytes: 127 };
  await images.load({ items: [a], selected: a.id, available, receipt });
  images.rendered("Saved to Documents/images/image-0123456789abcdef.png · 127 B");
  const picked = { ...b, favorite: true };
  await images.load({ items: [a, picked], selected: a.id, available });
  await images.search("image-search", "PNG", 1);
  images.rendered("Matches · 1");
  await images.click("image-pick-1", { action: "images_select", id: b.id });
  await images.load({ items: [a, picked], selected: b.id, available });
  await images.click("image-favorites");
  images.rendered("Favorites · 1");
  await images.click("image-remove");
  const retired = images.handle("image-remove-confirm");
  await images.click("image-favorites");
  await images.click("image-remove-confirm", null, retired);
  await images.click("image-remove-confirm");
  await images.click("image-export", { action: "images_export", id: b.id });
  images.clean();
}

async function verifyBooks() {
  const books = open("books");
  const available = ["a.txt", "b.txt", "c.txt"];
  const a = { id: "a", name: "a.txt", title: "Book A" };
  const b = { id: "b".repeat(16), context:"b".repeat(64), name: "b.txt", title: "Book B", passages: 10 };
  const c = { id: "c".repeat(16), context:"c".repeat(64), revision:"c".repeat(64), name: "c.txt", title: "Book C", passages: 2 };
  const current = { ...b, revision: "b".repeat(64), position: 0, passages: 2, chapter: "Start", text: "Chapter one" };
  // B can leave the shelf while C stays open. A reimport is a new decision,
  // even if the shelf row has the same ID and filename as before.
  const choice = open("books");
  const reading = { ...current, ...c };
  const refresh = (shelf: unknown[]) => choice.load({ shelf, current: reading, available: [] });
  await refresh([a, b, c]);
  await choice.click("book-pick-1");
  for (const moved of [[a, c], [a, { ...b, context: "e".repeat(64) }, c]]) {
    await choice.click("book-remove");
    const old = choice.handle("book-remove-confirm");
    await refresh(moved);
    await refresh([a, b, c]);
    await choice.click("book-remove-confirm", null, old);
    await choice.click("book-remove-confirm");
  }
  await choice.click("book-remove");
  const forB = choice.handle("book-remove-confirm");
  await refresh([{ ...b }, a, c]);
  await choice.click("book-remove-confirm", { action: "books_remove", id: b.id }, forB);
  choice.clean();
  await books.click("book-select");
  await books.load({ shelf: [a], available });
  await books.click("book-import", { action: "books_import", path: b.name });
  // Switching an import candidate must retire the previous confirmation,
  // including after returning to the same path. The open book stays put.
  await books.load({ shelf: [a], available, recentImport: "b.txt" });
  await books.click("book-remove");
  await books.click("book-file-next");
  await books.click("book-file-prev");
  await books.click("book-remove-confirm");
  await books.click("book-file-next");
  await books.click("book-remove");
  await books.click("book-latest");
  await books.click("book-remove-confirm");
  await books.click("book-remove");
  await books.load({ shelf: [a], available: ["c.txt"] });
  await books.click("book-remove-confirm");
  await books.click("book-remove");
  await books.load({ shelf: [a], available: ["c.txt"], status: "Ready" });
  await books.click("book-remove-confirm", { action: "books_remove", id: a.id });
  await books.load({ shelf: [a, b, c], current, available });
  books.rendered("On shelf · b.txt");
  await books.click("book-import");
  await books.click("book-next");
  books.rendered("On shelf · c.txt");
  await books.click("book-select", { action: "books_select", id: c.id });
  await books.load({ shelf: [c, a, b], current: { ...current, ...c }, available });
  await books.click("book-remove");
  books.rendered("c.txt");
  await books.click("book-next");
  await books.click("book-remove-confirm");
  await books.click("book-remove");
  books.rendered("a.txt");
  await books.click("book-remove-cancel");
  await books.click("book-remove-confirm");
  await books.click("book-remove");
  await books.click("book-remove-confirm", { action: "books_remove", id: a.id });
  const excerpts = [
    { index: 0, title: "Book B", text: "First note", passage: 1, chapter: "Start", revision: "b".repeat(64) },
    { index: 1, title: "Book C", text: "Second note", passage: 1, chapter: "Start", revision: "c".repeat(64) },
  ];
  await books.load({ shelf: [c, b], current: { ...current, ...c }, available, excerpts });
  books.rendered("On shelf · c.txt");
  books.rendered("Second note");
  await books.click("book-export", { action: "books_export", index: 1 });
  await books.click("book-excerpt-prev");
  books.rendered("First note");
  await books.click("book-export", { action: "books_export", index: 0 });
  await books.click("book-excerpt-next");
  await books.load({ shelf: [c, b], current, available, excerpts });
  // A missing match flag cannot turn the old text at this ordinal into today's passage.
  await books.click("book-excerpt", { action: "books_excerpt", revision: current.revision, position: 0, index: 2 });
  await books.load({ shelf: [c, b], current: { ...current, text: "First note" }, available, excerpts });
  await books.click("book-excerpt");
  books.rendered("First note");
  await books.click("book-export", { action: "books_export", index: 0 });
  const marked = { ...current, author: "宋人", position: 3, passages: 10, bookmarks: [0, 1, 6, 8] };
  await books.load({ shelf: [c, b], current: marked, available, excerpts });
  books.rendered("宋人");
  const add = { action: "books_bookmark", id: b.id, position: 3, bookmarks: [0, 1, 3, 6, 8] };
  await books.click("book-bookmark", add);
  await books.load({ shelf: [c, b], current: marked, available, excerpts, status: "Cannot update this book." });
  await books.click("book-bookmark", add);
  await books.load({ shelf: [c, b], current: { ...marked, bookmarks: add.bookmarks }, available, excerpts });
  books.rendered("Remove bookmark");
  await books.click("book-bookmark", { ...add, bookmarks: marked.bookmarks });
  await books.load({ shelf: [c, b], current: marked, available, excerpts });
  await books.click("book-bookmark-prev", { action: "books_locate", id:b.id, revision:current.revision, position:1 });
  await books.click("book-bookmark-next", { action: "books_locate", id:b.id, revision:current.revision, position:6 });
  await books.click("book-excerpt-return", { action: "books_locate", id:b.id, revision:current.revision, position:0 });
  await books.click("book-excerpt-next");
  await books.click("book-excerpt-return");
  await books.load({ shelf: [b], current: { ...marked, position: 2, bookmarks: [0] }, excerpts });
  await books.click("book-bookmark-prev", { action: "books_locate", id:b.id, revision:current.revision, position:0 });
  await books.click("book-bookmark-next");
  await books.click("book-excerpt-return");
  await books.load({ shelf: [b, c], current: marked, available, excerpts });
  await books.search("book-search", "book c", 1);
  await books.click("book-pick-1");
  await books.click("book-select", { action: "books_select", id: c.id });
  await books.click("book-smaller");
  books.rendered("16 px");

  // Saving a new passage must not redirect the next export if the write fails.
  const retry = open("books");
  const pending = { shelf: [b, c], current: { ...marked, text: "Third note" }, excerpts };
  const append = { action: "books_excerpt", revision: current.revision, position: 3, index: 2 };
  await retry.load(pending);
  await retry.click("book-excerpt-prev");
  await retry.click("book-excerpt", append);
  await retry.load({ shelf: [], current: null, excerpts: [], status: "Book storage access is unavailable." });
  await retry.click("book-export");
  await retry.load(pending);
  await retry.click("book-export", { action: "books_export", index: 0 });
  await retry.load({ ...pending, status: "Cannot update this book." });
  await retry.click("book-export", { action: "books_export", index: 0 });
  await retry.click("book-excerpt", append);
  await retry.load({ ...pending, excerpts: [...excerpts,
    { index: 7, title: b.title, text: "Third note", passage: 4, chapter: "Start", revision: "b".repeat(64) },
  ] });
  retry.rendered("Third note");
  await retry.click("book-export", { action: "books_export", index: 7 });
  // Full libraries still let readers select a prior excerpt. A different
  // revision with the same short identifier must not match.
  const library = { shelf: [{ ...b, passages: 500 }], current: { ...marked, text: "Excerpt 3", passages: 500 } };
  const full = Array.from({ length: 500 }, (_, index) => ({
    ...excerpts[0], index, passage: index + 1, text: "Excerpt " + index,
  }));
  const otherRevision = current.revision.slice(0, 16) + "d".repeat(48);
  await retry.load({ ...library, excerpts: full, current: { ...library.current, revision: otherRevision } });
  retry.rendered("Excerpt limit reached");
  await retry.click("book-excerpt");
  await retry.load({ ...library, excerpts: full });
  await retry.click("book-excerpt");
  retry.rendered("Excerpt 3");
  await retry.click("book-export", { action: "books_export", index: 3 });
  await retry.load({ ...library, excerpts: full.slice(0, 499), current: { ...library.current, revision: otherRevision } });
  await retry.click("book-excerpt", { ...append, revision: otherRevision, index: 499 });
  retry.clean();
  books.clean();
}

async function verifyVideo() {
  const video = open("video");
  const available = ["a.mp4", "b.mp4", "c.mp4"];
  const a = { id: "a", name: "a.mp4", title: "A" };
  const b = { id: "b", name: "b.mp4", title: "B" };
  const state = { available, position: 0, playing: false, playback: "local", subtitle_capable: true, subtitle_files: ["a.srt", "b.vtt"] };
  // Playhead ticks clone the list. A host switch can then replace the
  // highlighted video without changing its index in the playlist.
  const paged = open("video");
  const clips = Array.from({length: 7}, (_, index) => ({
    id: String(index), name: "clip-" + index + ".mp4", title: "Clip " + index,
  }));
  await paged.load({ ...state, playlist: clips, current: "0" });
  await paged.click("video-later");
  const fifth = paged.handle("video-pick-5");
  await paged.load({ ...state, playlist: structuredClone(clips), current: "0", position: 1 });
  await paged.click("video-pick-5", null, fifth);
  paged.rendered("In playlist · clip-5.mp4");
  await paged.click("video-earlier");
  await paged.load({ ...state, playlist: clips.toSpliced(5, 1, b), current: b.id });
  paged.handle("video-selected");
  await paged.click("video-earlier");
  await paged.click("video-next");
  await paged.click("video-prev");
  paged.handle("video-selected");
  paged.clean();

  const active = open("video");
  await active.load({ ...state, playlist: [a], current: a.id, surface: true, caption: "字幕", playing: true });
  active.checkTransportLayout();
  const paused = { ...state, playlist: [a], current: a.id, surface: true, caption: "One\nTwo\nThree" };
  await active.load({ ...paused, position: 6.15 });
  active.rendered("6.2s · Paused");
  await active.click("video-forward", { action: "video_seek", position: 16.15 });
  await active.load({ ...paused, position: 16.15 });
  active.rendered("16.2s · Paused");
  active.clean();
  await video.click("video-play");
  await video.load({ ...state, playlist: [b], current: b.id, opening: true });
  video.rendered("Opening…");
  video.rendered("File to load · a.srt");
  video.rendered("Load a subtitle file for the current video.");
  await video.click("video-play");
  await video.click("video-forward");
  for (const playing of [true, false]) {
    await video.load({ ...state, playlist: [b], current: b.id, playback: "browser", surface: true,
      playing, seeking: true, position: playing ? 2 : 3 });
    video.rendered((playing ? "2.0" : "3.0") + "s · Seeking…");
    for (const control of ["video-play", "video-pause", "video-forward", "video-back"]) {
      await video.click(control);
    }
  }
  await video.load({ ...state, playlist: [b], current: b.id, playing: true, pausing: true });
  video.rendered("Pausing…");
  await video.click("video-pause");
  await video.click("video-play");
  await video.load({ ...state, playlist: [a], current: a.id });
  await video.click("video-import", { action: "video_import", path: b.name });
  await video.load({ ...state, playlist: [a, b], current: b.id });
  await video.click("video-playlist-next", { action: "video_next" });
  await video.load({ ...state, playlist: [a, b], current: a.id });
  video.rendered("Current · a.mp4");
  video.rendered("Subtitles for a.mp4");
  await video.click("video-select", { action: "video_select", id: b.id });
  await video.click("video-playlist-previous", { action: "video_previous" });
  await video.click("video-next");
  video.rendered("In playlist · a.mp4");
  await video.click("video-caption-next");
  video.rendered("File to load · b.vtt");
  await video.click("video-subtitle", { action: "video_subtitle_file", path: "b.vtt" });
  await video.load({ ...state, playlist: [a, b], current: a.id, subtitle_files: [], subtitle_loaded: true });
  video.rendered("Subtitles loaded");
  await video.click("video-clear-subtitle", { action: "video_subtitle_clear" });
  await video.load({ ...state, playlist: [a, b], current: a.id, subtitle_capable: false });
  await video.click("video-subtitle");
  await video.click("video-clear-subtitle");
  await video.click("video-remove");
  await video.click("video-remove-confirm", { action: "video_remove", id: a.id });
  await video.load({ ...state, playlist: [b], current: b.id, playback: "unsupported" });
  video.rendered("In playlist · b.mp4");
  await video.click("video-play");
  await video.load({ ...state, playlist: [b], current: b.id, playback: "browser", subtitle_capable: false });
  await video.click("video-play", { action: "video_play" });
  await video.load({ ...state, playlist: [b], current: b.id, playback: "browser", surface: true, playing: true });
  video.rendered("video-output");
  video.rendered('"aspectRatio",' + (16 / 9));
  video.rendered('"minHeight",144');
  video.rendered('"maxHeight",360');
  await video.click("video-pause", { action: "video_pause" });
  await video.load({ ...state, playlist: [a, b], current: a.id, playing: true });
  await video.search("video-search", "B.MP4", 1);
  await video.click("video-pick-1");
  video.rendered("In playlist · b.mp4");
  await video.click("video-pause", { action: "video_pause" });
  await video.click("video-select", { action: "video_select", id: b.id });
  // Selecting the highlighted candidate changes playback ownership even when
  // the candidate itself stays pinned. Its previous removal gesture expires.
  await video.click("video-remove");
  const obsoleteSelectConfirmation = video.handle("video-remove-confirm");
  await video.click("video-select", { action: "video_select", id: b.id });
  await video.click("video-remove-confirm", null, obsoleteSelectConfirmation);
  await video.load({ ...state, playlist: [a, b], current: b.id });
  await video.click("video-remove");
  await video.click("video-remove-cancel");
  await video.click("video-remove-confirm");
  await video.click("video-remove");
  const sameCurrentConfirmation = video.handle("video-remove-confirm");
  // Current-item Select is absent: this no-op does not retire a valid prompt.
  await video.click("video-select");
  await video.click("video-remove-confirm", { action: "video_remove", id: b.id }, sameCurrentConfirmation);
  await video.click("video-remove");
  await video.click("video-remove-confirm", { action: "video_remove", id: b.id });
  video.clean();
}

async function verifyHomeSearch() {
  for (const [name, id, collection, extension] of [
    ["images", "image", "items", "png"],
    ["books", "book", "shelf", "txt"],
    ["video", "video", "playlist", "mp4"],
  ] as const) {
    const app = open(name);
    const prefix = "Imports/Sketches from our summer journey - ";
    const paths = ["First", "Ink", "Cloud", "Rain", "江上"].map(file => prefix + file + "." + extension);
    const suggested = open(name);
    const refresh = (recentImport: string, taken: string[] = []) => suggested.load({
      [collection]: taken.map(path => ({ name: path, id: path, title: path, edits: { brightness: 0 }, tags: [] })),
      available: paths,
      recentImport,
    });
    await refresh(paths[3]!);
    suggested.rendered("Latest from Files");
    const previous = suggested.handle(id + "-file-prev");
    const next = suggested.handle(id + "-file-next");
    await suggested.click(id + "-import", { action: name + "_import", path: paths[3] });

    // The current path stays visible, but both neighbors have changed.
    await suggested.load({ [collection]: [], available: [paths[0], paths[3], paths[1]], recentImport: paths[3] });
    await suggested.click(id + "-file-next", null, next);
    await suggested.click(id + "-import", { action: name + "_import", path: paths[3] });
    await suggested.click(id + "-file-prev", null, previous);
    await suggested.click(id + "-import", { action: name + "_import", path: paths[3] });
    await refresh(paths[3]!);
    await suggested.click(id + "-file-prev");
    const latest = suggested.handle(id + "-latest");
    await refresh(paths[4]!);
    await suggested.click(id + "-latest", null, latest);
    await suggested.click(id + "-import", { action: name + "_import", path: paths[2] });
    await suggested.click(id + "-latest");
    await suggested.click(id + "-import", { action: name + "_import", path: paths[4] });
    await refresh(paths[4]!, [paths[4]!]);
    await suggested.click(id + "-latest");
    await suggested.click(id + "-import", { action: name + "_import", path: paths[0] });
    suggested.clean();
    const load = (available: string[]) => app.load({ [collection]: [], available });
    await load(paths);
    await app.click(id + "-browse");
    app.rendered(id + "-source-search");
    app.rendered(prefix + "Ink." + extension);
    await app.search(id + "-source-search", "missing", 1);
    app.rendered("No matches");
    await app.click(id + "-browse");
    await app.click(id + "-import", { action: name + "_import", path: paths[0] });
    await app.click(id + "-browse");
    await app.search(id + "-source-search", " INK ", 2);
    await app.click(id + "-source-pick-1");
    await load([...paths].reverse());
    await app.click(id + "-import", { action: name + "_import", path: paths[1] });
    await app.click(id + "-browse");
    await app.search(id + "-source-search", "江上", 3);
    await app.click(id + "-source-pick-0");
    await app.click(id + "-import", { action: name + "_import", path: paths[4] });
    app.clean();
  }
}

async function verifyExportRetrieval() {
  const reader = open("books");
  const copies = ["Documents/excerpt-0123456789abcdef.txt", "Archive/excerpt-0123456789abcdef.txt"];
  const otherPaths = [
    "Imports/excerpt-0123456789abcdef.txt", copies[0] + ".backup",
    "Documents/excerpt-0123456789abcde.txt", "Documents/excerpt-0123456789abcdef0.txt",
    "Documents/excerpt-0123456789ABCDEF.txt", "Documents/excerpt-0123456789abcdeg.txt",
    "Documents/books/excerpt-0123456789abcdef.txt",
  ];
  for (const path of copies) {
    await reader.load({ shelf: [], available: [...otherPaths, path] });
    await reader.click("book-exports");
    reader.rendered("Choose a saved copy to import.");
    await reader.click("book-source-pick-0");
    await reader.click("book-import", { action: "books_import", path });
  }
  reader.clean();

  for (const [name, prefix, collection, first, second, other] of [
    ["books", "book", "shelf", "Documents/article-0123456789abcdef.txt",
      "Archive/article-0123456789abcdef.txt", "Documents/books/excerpt-0123456789ab.md"],
    ["images", "image", "items", "Documents/images/image-0123456789abcdef.png",
      "Documents/images/image-0000000000000000.png", "Documents/images/image-1111111111111111.png"],
  ] as const) {
    const app = open(name);
    const load = (available: string[]) => app.load({ [collection]: [], available });
    const picked = (path: string) => ({ action: name + "_import", path });
    const imported = "Imports/" + first.split("/").at(-1);
    await load([imported, first + ".backup", first, second, other]);
    await app.click(prefix + "-exports");
    app.rendered("Choose a saved copy to import.");
    await app.click(prefix + "-browse");
    await app.click(prefix + "-import", picked(imported));
    await app.click(prefix + "-exports");
    await app.click(prefix + "-source-pick-1");
    await app.click(prefix + "-import", picked(second));
    await app.click(prefix + "-exports");
    await app.click(prefix + "-source-pick-2");
    await app.click(prefix + "-import", picked(other));
    await load([first]);
    await app.click(prefix + "-exports");
    await app.click(prefix + "-source-pick-0");
    await app.click(prefix + "-import", picked(first));
    await app.click(prefix + "-exports");
    await load([]);
    app.rendered("No more saved copies to import.");
    await app.click(prefix + "-source-pick-0");
    await app.click(prefix + "-browse");
    await app.click(prefix + "-import");
    app.clean();
  }
}

async function verifyShelfLookup() {
  const books = open("books");
  const available = ["a.txt", "b.txt"];
  const first = { id: "a", name: "a.txt", title: "Shared Title", author: "Ada Lovelace", passages: 3 };
  const second = { id: "b", name: "b.txt", title: "Shared Title", author: "Café Reader", passages: 5 };
  const read = (book: typeof first) => ({
    id: book.id,
    title: book.title,
    author: book.author,
    chapter: "Start",
    position: 0,
    passages: book.passages,
    text: "Chapter one",
  });

  // Both books share a title, so only the secondary fields can narrow the shelf.
  await books.load({ shelf: [first, second], current: read(first), available });
  // The query arrives decomposed, so a single match proves both sides compare as NFC.
  await books.search("book-search", "Café Reader".normalize("NFD"), 1);
  books.rendered("Matches · 1");
  // The current book renders no pick button, so only the other row can be chosen.
  await books.click("book-pick-1");
  await books.click("book-select", { action: "books_select", id: second.id });

  // The exact original file name narrows the shelf, and the pick keeps its shelf index.
  await books.load({ shelf: [first, second], current: read(second), available });
  await books.click("book-clear");
  await books.search("book-search", first.name, 2);
  books.rendered("Matches · 1");
  await books.click("book-pick-0");
  await books.click("book-select", { action: "books_select", id: first.id });

  books.clean();

  // Both rows have the same title. Opening the second book retires the
  // old confirmation, even if a new dialog targets that same book.
  const removal = open("books");
  const shelf = [first, second];
  await removal.load({ shelf, current: read(first), available });
  await removal.click("book-next");
  await removal.click("book-remove");
  const beforeOpen = removal.handle("book-remove-confirm");
  await removal.click("book-select", { action: "books_select", id: second.id });
  await removal.load({ shelf, current: read(second), available });
  await removal.click("book-remove");
  removal.rendered("Remove b.txt and its bookmarks?");
  const confirmed = removal.handle("book-remove-confirm");
  await removal.click("book-remove-confirm", null, beforeOpen);
  await removal.click("book-remove-confirm", { action: "books_remove", id: second.id }, confirmed);
  await removal.load({ shelf: [first], current: read(first), available });
  removal.rendered("On shelf · a.txt");
  await removal.click("book-remove-confirm", null, confirmed);

  // A damaged index publishes an empty shelf. No stale target survives
  // that state, including when the same book is restored.
  await removal.click("book-remove");
  const beforeRecovery = removal.handle("book-remove-confirm");
  await removal.load({ shelf: [], current: null, available: [],
    status: "Could not open the saved library. Restore the index and reload." });
  await removal.click("book-select");
  await removal.click("book-remove");
  await removal.click("book-remove-confirm", null, beforeRecovery);
  await removal.load({ shelf: [first], current: read(first), available });
  await removal.click("book-remove-confirm");
  removal.clean();
}

async function verifyNotesLookup() {
  const books = open("books");
  await books.load({
    shelf: [],
    excerpts: [
      { index: 3, title: "Sapiens — Passage 1", chapter: "Part One", text: "Nothing in biology makes sense except in the light of evolution", passage: 1 },
      { index: 11, title: "Cosmos — Passage 9", chapter: "Chapter IX", text: "The shores of the cosmic ocean await the wanderer", passage: 9 },
    ],
  });
  await books.search("excerpt-search", "Nothing in biology makes sense", 1);
  await books.search("excerpt-search", "Part One", 2);
  await books.click("excerpt-pick-0");
  await books.click("book-export", { action: "books_export", index: 3 });
  books.clean();
}

async function verifyReadingContext() {
  const reader = open("books");
  const first = { id: "a".repeat(16), title: "Entry", name: "story.txt", passages: 3, revision: "a".repeat(64) };
  const other = { ...first, name: "flight.txt", id: "b".repeat(16), revision: "b".repeat(64) };
  const note = { index: 0, title: first.title, chapter: "Entry", passage: 1, text: "# North", revision: first.revision };
  const excerpts = [note, { ...note, index: 1, revision: other.revision, text: "South" }];
  const shelf = [first, other];
  await reader.load({ shelf, current: { ...first, position: 0, text: note.text }, excerpts });
  const save = reader.handle("book-excerpt");
  const next = reader.handle("book-page-next");
  const exported = reader.handle("book-export");
  await reader.load({ shelf, current: { ...other, position: 1, text: "East" }, excerpts });
  await reader.click("book-excerpt", null, save);
  await reader.click("book-page-next", null, next);
  await reader.click("book-excerpt", { action: "books_excerpt", revision: other.revision, position: 1, index: 2 });
  await reader.click("book-excerpt-prev");
  await reader.click("book-export", null, exported);
  await reader.click("book-export", { action: "books_export", index: 0 });

  // Reimporting the same bytes as Markdown changes the passage projection.
  const altered = { ...first, name: "story.md" };
  const replaced = { shelf: [altered], excerpts: [{ ...note, matchesCurrent: false }] };
  await reader.load({ ...replaced, current: { ...altered, position: 1, text: "East" } });
  await reader.click("book-excerpt-return");
  await reader.load({ ...replaced, current: { ...altered, position: 0, text: "North" } });
  await reader.click("book-excerpt", { action: "books_excerpt", revision: first.revision, position: 0, index: 1 });
  await reader.load({ shelf: [], excerpts: [note] });
  await reader.click("book-export", { action: "books_export", index: 0 });
  reader.clean();
}

async function verifyExcerptSource() {
  const books = open("books");
  const original = { id: "a".repeat(16), context:"c".repeat(64), revision:"a".repeat(64), title: "Journeys", name: "first.txt", passages: 8 };
  const other = { ...original, id: "b".repeat(16), context:"d".repeat(64), revision:"b".repeat(64), name: "second.txt" };
  const note = { index: 0, title: original.title, passage: 2, text: "North", revision: original.context };
  const current = { ...other, revision:other.context, position: 1, text: "South" };
  await books.load({ shelf: [original, other], current, excerpts: [note] });
  books.rendered("Open source book");
  const originalOpen = books.handle("book-excerpt-open");
  await books.click("book-remove");
  await books.click("book-excerpt-open", { action: "books_select", id: original.id });
  await books.click("book-remove-confirm");
  await books.click("book-excerpt-return");
  await books.load({ shelf: [other, original], current: { ...original, revision:original.context, position: 6 }, excerpts: [note] });
  await books.click("book-excerpt-open");
  await books.click("book-excerpt-return", { action: "books_locate", id:original.id, revision:original.context, position:1 });
  await books.load({ shelf: [other], current, excerpts: [note] });
  books.rendered("Source unavailable. You can still export this excerpt.");
  await books.click("book-excerpt-open");
  await books.click("book-excerpt-return");
  await books.click("book-export", { action: "books_export", index: 0 });
  await books.load({ shelf: [original, original, other], current, excerpts: [note] });
  await books.click("book-excerpt-open");
  await books.load({ shelf: [original, other], current, excerpts: [{ ...note, passage: 9 }] });
  await books.click("book-excerpt-open");
  await books.load({ shelf: [other, original], current, excerpts: [note] });
  await books.click("book-excerpt-open", { action: "books_select", id: original.id });
  // Raw source identity never redeems a context-free legacy excerpt.
  await books.load({shelf:[original, other], current,
    excerpts:[{...note, revision:original.revision, matchesCurrent:true}]});
  await books.click("book-excerpt-open", null, originalOpen);
  await books.click("book-excerpt-open");
  await books.click("book-excerpt-return");
  await books.load({shelf:[{...original, context:undefined}], current,
    excerpts:[{...note, revision:original.revision}]});
  await books.click("book-excerpt-open");
  await books.click("book-excerpt-return");
  books.clean();
}

async function verifyTagEditing() {
  const images = open("images");
  const other = { id: "b", name: "b.png", edits: {}, tags: [] };
  const load = (tags: string[], selected = "a") =>
    images.load({ items: [{ id: "a", name: "a.jpg", edits: {}, tags }, other], selected });
  const toggle = (tag: string) => ({ action: "images_tag", id: "a", tag });
  await load([]);
  await images.click("image-tags");
  await images.click("image-tag-add");
  await images.search("image-tag-input", "bad\u0000value", 1);
  images.rendered("Use text without control characters.");
  await images.click("image-tag-add");
  const exact = "🌱".repeat(8);
  await images.search("image-tag-input", exact + "a", 2);
  images.rendered("Use at most 32 UTF-8 bytes.");
  await images.click("image-tag-add");
  await images.search("image-tag-input", " " + exact + " ", 3);
  await images.appearance("light");
  await images.click("image-tag-add", { action: "images_add_tag", id: "a", tag: exact });
  await load([exact]);
  await images.click("image-tags");
  images.rendered("Remove · " + exact);
  await images.search("image-tag-input", exact, 4);
  images.rendered("This tag is already on the image.");
  await images.click("image-tag-add");
  await images.click("image-tag-remove-0", toggle(exact));
  await load([]);
  await images.click("image-tag-cancel");
  await images.click("image-tags");
  await images.click("image-tag-add");
  await images.search("image-tag-input", "discard on selection", 5);
  await images.click("image-next", { action: "images_select", id: "b" });
  await load([], "b");
  await images.click("image-tag-add");
  await images.click("image-tags");
  await images.click("image-tag-add");
  await images.click("image-prev", { action: "images_select", id: "a" });
  const full = Array.from({ length: 16 }, (_, index) => "tag " + index);
  await load(full);
  await images.click("image-tag");
  await images.click("image-tags");
  images.rendered("Remove a tag before adding another.");
  await images.click("image-tag-remove-15", toggle("tag 15"));
  await load(full.slice(0, 15));
  await images.click("image-tag", { action: "images_add_tag", id: "a", tag: "picked" });
  await load([...full.slice(0, 15), "picked"]);
  await images.click("image-tag", toggle("picked"));
  images.clean();
}

async function verifyTagsLookup() {
  const images = open("images");
  const available = ["a.jpg", "b.png", "c.png"];
  const a = {
    id: "a", name: "a.jpg", meta: "2 × 2", edits: { brightness: 0 },
    hidden: false, favorite: false, tags: ["picked"], labels: "",
  };
  const b = {
    id: "b", name: "b.png", meta: "2 × 2", edits: { brightness: 0 },
    hidden: false, favorite: false, tags: [], labels: "",
  };
  const c = {
    id: "c", name: "c.png", meta: "2 × 2", edits: { brightness: 0 },
    hidden: true, favorite: false, tags: ["picked"], labels: "",
  };
  await images.load({ items: [a, b, c], selected: b.id, available });
  await images.search("image-search", "picked", 2);
  images.rendered("Matches · 1");
  await images.click("image-pick-0", { action: "images_select", id: a.id });
  images.clean();
}

async function verifyCaptionsLookup() {
  const video = open("video");
  const a = { id: "a", name: "a.mp4", title: "A" };
  const state = {
    available: ["a.mp4", "b.mp4"],
    playlist: [a],
    current: a.id,
    position: 0,
    playing: false,
    playback: "local",
    subtitle_capable: true,
    subtitle_files: ["a.srt", "b.vtt", "c.vtt"],
  };
  await video.load(state);
  video.rendered("Search subtitles");
  video.rendered("Current · a.mp4");
  video.rendered("File to load · a.srt");
  await video.click("video-caption-next");
  video.rendered("File to load · b.vtt");
  await video.click("video-caption-prev");
  video.rendered("File to load · a.srt");
  await video.search("caption-search", "b.vtt", 1);
  video.rendered("Matches · 1");
  await video.click("caption-pick-1");
  video.rendered("File to load · b.vtt");
  await video.search("caption-search", "vtt", 2);
  await video.click("caption-pick-2");
  video.rendered("File to load · c.vtt");
  await video.click("video-subtitle", { action: "video_subtitle_file", path: "c.vtt" });
  video.clean();
}

async function verifyCollectedReading() {
  const board = open("staging-board");
  await board.load({ items: [{ id: "a", title: "A", canRead: false }] });
  await board.click("board-read");
  await board.load({ items: [{ id: "a", title: "A", canRead: true }], saveBlocked: true });
  await board.click("board-read", { action: "read_collected", id: "a" });

  const reader = open("feed-reader");
  const articles = [
    { id: "a", title: "Same Title", pages: ["a.1", "a.2"] },
    { id: "b", title: "Same Title", pages: ["b.1", "b.2"] },
  ];
  await reader.load({ articles, openArticle: "b", progress: { id: "b", page: 1 } });
  reader.rendered("b.2");
  // A manual page change stays put instead of re-jumping to the opened article.
  await reader.click("article-page-prev");
  reader.rendered("b.1");
  await reader.load({ articles, openArticle: "a", progress: { id: "a", page: 8 } });
  reader.rendered("a.1");
  const duplicate = articles[1]!;
  await reader.load({articles: [...articles, duplicate], openArticle: "b"});
  await reader.click("article-page");
  reader.rendered("a.2");
  await reader.load({articles, openArticle: "absent"});
  await reader.click("article-page-prev");
  reader.rendered("a.1");
  board.clean();
  await reader.load({ articles, feed: { source: "welcome", revision: 0, upgrade: "available", canOpen: false, pending: false } });
  await reader.click("reader-source-menu");
  await reader.click("reader-feed-upgrade", { action: "review_feed_update" });
  await reader.load({ articles, feed: { source: "welcome", revision: 0, upgrade: "confirm", canOpen: false, pending: false } });
  await reader.load({ articles, feed: { source: "welcome", revision: 0, upgrade: "confirm", canOpen: false, pending: false }, openArticle: "b" });
  await reader.click("reader-feed-cancel", { action: "cancel_feed_update" });
  reader.clean();
}

await verifyCollectedReading();
await verifyExportRetrieval();
await verifyShelfLookup();
await verifyNotesLookup();
await verifyReadingContext();
await verifyExcerptSource();
await verifyTagEditing();
await verifyTagsLookup();
await verifyCaptionsLookup();
await verifyHomeSearch();
await verifyReading();
await verifyPassages();
await verifyPassageSource();
await verifyCandidateRemoval("image");
await verifyCandidateRemoval("video");
await verifyImages();
await verifyBooks();
await verifyVideo();
console.log("Foundation media control contracts passed");

{
  const books = open("books");
  const id = "d".repeat(16), revision = "d".repeat(64);
  const current = {id, revision, title:"Unexcerpted book", author:"", chapter:"Chapter", position:0, passages:18, text:"not the match", bookmarks:[]};
  const value = {shelf:[{id, name:"long.txt", title:current.title, author:"", passages:18}], current, excerpts:[], available:[]};
  await books.load(value);
  await books.search("book-text-search", "hidden phrase", 101, {action:"books_cancel_search"});
  await books.click("book-find-text", {action:"books_search", id, revision, token:1, query:"hidden phrase"});
  const response = (offset: number, passages: string[]) => ({id, revision, token:1, query:"hidden phrase", offset,
    within:0, total:18, next:offset + passages.length, nextWithin:0,
    passages:passages.map((text, index) => ({position:offset + index, offset:0, text, end:true}))});
  assert.equal(await books.message("book_passages", response(0, Array<string>(16).fill("not the match"))), true);
  // A refresh of the same publication must keep the in-flight read.
  await books.load({...value, current:{...current}, status:"Refreshing"});
  assert.equal(await books.message("book_passages", response(16, ["not this", "hidden phrase only in the final passage"])), true);
  await books.click("book-match-next", {action:"books_locate", id, revision, position:17});
  await books.load({...value, current:{...current, position:17, text:"hidden phrase only in the final passage"}});
  await books.click("book-match-prev", {action:"books_locate", id, revision, position:17});
  await books.search("book-text-search", "cancelled", 102, {action:"books_cancel_search"});
  assert.equal(await books.message("book_passages", {id, revision, token:1, query:"hidden phrase", offset:16, total:18, passages:["old", "old"]}), false);
  books.clean();

  // The host stops reading on a publication change. Returning to the same
  // book must not revive the cancelled cursor, even if its last chunk arrives.
  const other = {...current, id:"a".repeat(16), revision:"a".repeat(64), title:"Other book"};
  const shelf = [...value.shelf, {id:other.id, name:"other.txt", title:other.title, author:"", passages:18}];
  for (const next of [other, {...current, revision:"b".repeat(64)}, null]) {
    const reader = open("books");
    await reader.load({...value, shelf});
    await reader.search("book-text-search", "hidden phrase", 101, {action:"books_cancel_search"});
    await reader.click("book-find-text", {action:"books_search", id, revision, token:1, query:"hidden phrase"});
    const part = response(0, Array<string>(16).fill("not the match"));
    const last = response(16, ["not this", "hidden phrase at the end"]);
    assert.equal(await reader.message("book_passages", part), true);
    reader.rendered("Searching whole book · 16 / 18");
    await reader.load({...value, shelf, current:next});
    assert.equal(await reader.message("book_passages", {id, revision, token:1, query:"hidden phrase",
      error:"book read unavailable"}), false);
    await reader.load({...value, shelf});
    await reader.click("book-search-cancel");
    assert.equal(await reader.message("book_passages", last), false);
    await reader.click("book-match-next");
    await reader.click("book-find-text", {action:"books_search", id, revision, token:2, query:"hidden phrase"});
    assert.equal(await reader.message("book_passages", {...part, token:2}), true);
    assert.equal(await reader.message("book_passages", last), false);
    assert.equal(await reader.message("book_passages", {...last, token:2}), true);
    await reader.click("book-match-next", {action:"books_locate", id, revision, position:17});
    reader.clean();
  }
}

{
  const books = open("books");
  const id = "c".repeat(16), revision = "d".repeat(64);
  const current = {id, revision, title:"Crossing", author:"", chapter:"Two", position:5,
    passages:11, text:"Harbor", bookmarks:[], annotation:null};
  const load = (chapterWindow: unknown, version = revision) => books.load({
    shelf:[{id, name:"crossing.md", title:current.title}], available:[], excerpts:[],
    current:{ ...current, revision:version, chapterWindow },
  });
  const window = {previous:0, start:4, next:9};
  const locate = (position: number) => ({action:"books_locate", id, revision, position});
  await load(window);
  const stale = books.handle("book-chapter-next");
  await books.click("book-chapter-prev", locate(0));
  await books.click("book-chapter-start", locate(4));
  await books.click("book-chapter-next", locate(9));
  await load(window, "a".repeat(64));
  await books.click("book-chapter-next", null, stale);
  // Same edition, new passage. The original press can arrive before the
  // host has flushed the new page into the numeric listener tree.
  for (const button of ["book-page-next", "book-chapter-next"]) {
    await load(window);
    const old = books.handle(button);
    books.queueState({
      shelf:[{id, name:"crossing.md", title:current.title}], available:[], excerpts:[],
      current:{...current, position:6, text:"Harbor lights", chapterWindow:window},
    });
    await books.click(button, null, old);
    await books.click(button, locate(button === "book-page-next" ? 7 : 9));
  }
  const loadStarts = (chapterStarts: unknown) => books.load({
    shelf:[{id, name:"crossing.md", title:current.title}], available:[], excerpts:[],
    current:{...current, chapterStarts},
  });
  await loadStarts([0,4,9]);
  await books.click("book-chapter-prev", locate(0));
  await books.click("book-chapter-start", locate(4));
  await books.click("book-chapter-next", locate(9));
  for (const bad of [[], [0], [1,4], [0,4,4], [0,9,4], [0,4,11], [0,4.5,9], [0,"4",9], [0,null,9]]) {
    await loadStarts(bad);
    await books.click("book-chapter-prev");
    await books.click("book-chapter-start");
    await books.click("book-chapter-next");
    await books.click("book-page-next", locate(6));
  }
  for (const invalid of [undefined, null, {...window, next:11}, {...window, next:5},
    {...window, previous:4}, {...window, previous:-1}, {...window, start:6}, {...window, start:4.1}]) {
    await load(invalid);
    await books.click("book-chapter-prev");
    await books.click("book-chapter-next");
    await books.click("book-chapter-start");
    await books.click("book-page-next", locate(6));
  }
  books.clean();
}

{
  const books = open("books");
  const id = "1".repeat(16), revision = "a".repeat(64);
  const current = {id, revision, title:"River", author:"", chapter:"One", position:0,
    passages:2, text:"Upstream", bookmarks:[], annotation:null};
  const load = (value: unknown) => books.load({shelf:[{id, name:"river.txt", title:"River"}],
    current, available:[], excerpts:[], viewPreferences:{version:1, value}});
  const larger = JSON.stringify({version:1, size:20, tone:"system"});
  const paper = JSON.stringify({version:1, size:20, tone:"paper"});
  await load(null);
  await books.click("book-larger", {action:"store_view_preferences", expected:null, value:larger});
  // No confirmation means the old settings still own the next edit.
  await books.click("book-larger", {action:"store_view_preferences", expected:null, value:larger});
  await load(larger);
  books.rendered("20 px");
  await books.click("book-theme", {action:"store_view_preferences", expected:larger, value:paper});
  await load(paper);
  books.rendered("Page · Paper");
  await books.click("book-smaller", {action:"store_view_preferences", expected:paper,
    value:JSON.stringify({version:1, size:18, tone:"paper"})});
  for (const bad of ["{", 18, '{"version":2,"size":18,"tone":"paper"}',
    '{"version":1,"size":19,"tone":"paper"}', '{"version":1,"size":18,"tone":"custom"}',
    '{"version":1,"size":18,"tone":"paper","extra":true}']) {
    await load(bad);
    await books.click("book-larger");
  }
  books.clean();
}

{
  const books = open("books");
  const id = "e".repeat(16), revision = "e".repeat(64);
  const current = {id, revision, title:"Annotated book", author:"", chapter:"Chapter", position:1, passages:2, text:"The selected body", bookmarks:[], annotation:null};
  const value = {shelf:[{id, name:"annotated.txt", title:current.title, author:"", passages:2}], current, excerpts:[], available:[]};
  await books.load(value);
  const highlighted = {highlight:true, note:""};
  await books.click("book-highlight", {action:"books_annotation", id, revision, position:1, expected:null, value:highlighted});
  await books.load({...value, current:{...current, annotation:highlighted}});
  await books.click("book-edit-note");
  const field = books.handle("book-note-draft");
  await books.search("book-note-draft", "讨", 199, null, field);
  await books.search("book-note-draft", "讨论", 200, null, field);
  books.rendered("讨论");
  await books.search("book-note-draft", "讨论🙂", 201);
  const annotation = {highlight:true, note:"讨论🙂"};
  await books.click("book-save-note", {action:"books_annotation", id, revision, position:1, expected:highlighted, value:annotation});
  await books.load({...value, current:{...current, annotation}});
  await books.click("book-save-note");
  await books.click("book-edit-note");
  await books.search("book-note-draft", "late input", 202, null, field);
  await books.click("book-save-note");
  let epoch = 202;
  for (const stale of ["book-save-note", "book-cancel-note"]) {
    await books.search("book-note-draft", "discarded draft", ++epoch);
    books.queueClick("book-edit-note");
    await books.click(stale);
    const fresh = books.handle("book-note-draft");
    await books.search("book-note-draft", "fresh draft", ++epoch, null, fresh);
    await books.click("book-save-note", {action:"books_annotation", id, revision, position:1, expected:annotation,
      value:{highlight:true, note:"fresh draft"}});
  }
  await books.load({...value, current:{...current, id:"f".repeat(16), revision:"f".repeat(64), annotation:null}});
  await books.click("book-save-note");
  // A receipt can arrive before the next Edit click on the same passage.
  await books.load({...value, current:{...current, annotation}});
  const updated = {highlight:true, note:"fresh draft"};
  books.queueState({...value, current:{...current, annotation:updated}});
  await books.click("book-edit-note");
  await books.search("book-note-draft", "next draft", ++epoch);
  await books.click("book-save-note", {action:"books_annotation", id, revision, position:1, expected:updated,
    value:{highlight:true, note:"next draft"}});
  books.queueState({...value, current:{...current, position:0}});
  await books.click("book-edit-note");
  await books.search("book-note-draft", "wrong passage", ++epoch);
  await books.click("book-save-note");
  books.clean();
}

// Same source bytes can render differently as TXT and Markdown. An old
// context-free excerpt must not navigate the replacement interpretation.
{
  const books = open("books");
  const raw = "8".repeat(64), rendered = "9".repeat(64), id = raw.slice(0, 16);
  await books.load({
    shelf:[{id, context:rendered, title:"Markdown heading", author:"", name:"same.md", passages:2}],
    current:{id, revision:rendered, title:"Markdown heading", author:"", chapter:"Heading", position:1, passages:2, text:"Rendered Markdown body"},
    excerpts:[{index:0, revision:raw, title:"same.txt", chapter:"Section 1", passage:1, text:"# Heading from original TXT"}],
    available:[],
  });
  await books.click("book-excerpt-return");
  books.clean();
}

{
  const books = open("books");
  const id = "7".repeat(16), revision = "6".repeat(64);
  await books.load({shelf:[{id, context:revision, title:"Old notes", name:"old.txt", passages:1}],
    current:{id, revision, position:0, passages:1, text:"Current interpretation", annotationLegacy:true,
      annotation:{legacyContextUnavailable:true}}, excerpts:[], available:[]});
  books.rendered("Earlier notes are retained. Their book format could not be verified, so they have not been applied.");
  await books.click("book-highlight");
  await books.click("book-edit-note");
  books.clean();
}
