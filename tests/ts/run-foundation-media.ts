/**
 * Drive the compiled Foundation controls through their public event and state
 * hooks. Host persistence, image conversion and playback need separate tests.
 * Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
 */
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import vm from "node:vm";

interface AppContext {
  __cavettoReceive?: (message: { type: string; value?: unknown }) => string;
  __cavettoDispatchEvent?: (event: { publicId: string; eventType: string }) => void;
  __cavettoTick?: () => void;
}

function open(app: "images" | "books" | "video") {
  const file = "dist/" + app + ".debug.js";
  if (!fs.existsSync(file)) {
    execFileSync(process.execPath, ["tools/build.mjs", "--target=" + app, "--profile=debug"]);
  }
  const batches: string[] = [];
  const ctx: AppContext & Record<string, unknown> = {
    console, setTimeout, clearTimeout, queueMicrotask,
    cavettoEmit: (batch: string) => batches.push(batch),
  };
  vm.runInNewContext(fs.readFileSync(file, "utf8"), ctx, { filename: file });
  const { __cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick } = ctx;
  assert.ok(receive && dispatch && tick, app + " missing public controls");
  return {
    async load(value: unknown) {
      batches.length = 0;
      receive({ type: "state", value });
      await tick();
    },
    async click(publicId: string, expected: unknown = null) {
      batches.length = 0;
      dispatch({ publicId, eventType: "click" });
      await tick();
      assert.deepEqual(JSON.parse(receive({ type: "drain" })), expected, publicId);
    },
    rendered(value: string) {
      assert.ok(batches.some(batch => batch.includes(value)), "Expected a Scene mutation for " + value);
    },
  };
}

async function verifyImages() {
  const images = open("images");
  const available = ["a.jpg", "b.png", "c.png"];
  const a = {
    id: "a", name: "a.jpg", meta: "2 × 2", edits: { brightness: 0 },
    hidden: false, favorite: false, tags: [], labels: "",
  };
  const b = { ...a, id: "b", name: "b.png" };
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
  const receipt = { status: "saved", file: "Documents/images/export.png", bytes: 127 };
  await images.load({ items: [a], selected: a.id, available, receipt });
  images.rendered("Saved to Documents/images/export.png · 127 B");
}

async function verifyBooks() {
  const books = open("books");
  const available = ["a.txt", "b.txt", "c.txt"];
  const a = { id: "a", name: "a.txt", title: "Book A" };
  const b = { id: "b", name: "b.txt", title: "Book B" };
  const c = { id: "c", name: "c.txt", title: "Book C" };
  const current = { ...b, position: 0, passages: 2, chapter: "Start", text: "Chapter one" };
  await books.click("book-select");
  await books.load({ shelf: [a], available });
  await books.click("book-import", { action: "books_import", path: b.name });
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
    { index: 0, title: "Book B", text: "First note", passage: 1, chapter: "Start", revision: "b01" },
    { index: 1, title: "Book C", text: "Second note", passage: 1, chapter: "Start", revision: "c02" },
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
  await books.click("book-excerpt", { action: "books_excerpt" });
  books.rendered("First note");
  await books.click("book-export", { action: "books_export", index: 0 });
  const marked = { ...current, author: "宋人", position: 3, passages: 10, bookmarks: [0, 1, 6, 8] };
  await books.load({ shelf: [c, b], current: marked, available, excerpts });
  books.rendered("宋人");
  await books.click("book-bookmark-prev", { action: "books_page", delta: -2 });
  await books.click("book-bookmark-next", { action: "books_page", delta: 3 });
  await books.click("book-excerpt-return", { action: "books_page", delta: -3 });
  await books.click("book-excerpt-next");
  await books.click("book-excerpt-return");
  await books.load({ shelf: [b], current: { ...marked, position: 2, bookmarks: [0] }, excerpts });
  await books.click("book-bookmark-prev", { action: "books_page", delta: -2 });
  await books.click("book-bookmark-next");
  await books.click("book-excerpt-return");
}

async function verifyVideo() {
  const video = open("video");
  const available = ["a.mp4", "b.mp4", "c.mp4"];
  const a = { id: "a", name: "a.mp4", title: "A" };
  const b = { id: "b", name: "b.mp4", title: "B" };
  const state = { available, position: 0, playing: false, playback: "local", subtitle_files: ["a.srt", "b.vtt"] };
  await video.click("video-play");
  await video.load({ ...state, playlist: [b], current: b.id, opening: true });
  video.rendered("Opening…");
  video.rendered("Load a subtitle file for the current video.");
  await video.click("video-play");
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
  await video.click("video-select", { action: "video_select", id: b.id });
  await video.click("video-playlist-previous", { action: "video_previous" });
  await video.click("video-next");
  video.rendered("In playlist · a.mp4");
  await video.click("video-caption-next");
  video.rendered("b.vtt");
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
  await video.click("video-pause", { action: "video_pause" });
}

await verifyImages();
await verifyBooks();
await verifyVideo();
console.log("Foundation media control contracts passed");
