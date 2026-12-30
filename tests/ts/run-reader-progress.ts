// Spec: docs/product/features/FTR-ECO-003-article-save.md
// Compiled Reader + actual Web coordinator blocks; storage is an isolated Map.
// This does not claim browser OPFS, native Host input or rendered frames.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { build } from "esbuild";
import { debugBundle } from "./foundation-bundle.js";

const web = readFileSync("platforms/web/cavetto-foundation.js", "utf8");
function block(start: string, end: string) {
  const from = web.indexOf(start);
  const to = web.indexOf(end, from);
  assert.ok(from >= 0 && to > from, start);
  return web.slice(from, to);
}
interface Position { id: string; page: number }
interface Article { id: string; title: string; pages: string[] }
const saved = new Map<string, Position | string>();
const writes: string[] = [];
let rejectCheckpoint = false;
let storageAttempts = 0;

// Expose the private allowlist only in memory. Load the full module so its
// local constants and imported Board keys always come from the same revision.
const bundle = await build({
  stdin: { contents: web + "\nexport { statePath };", resolveDir: "platforms/web", sourcefile: "cavetto-foundation.js" },
  bundle: true, format: "esm", platform: "node", write: false,
});
const [moduleFile] = bundle.outputFiles;
assert.ok(moduleFile);
const paths: { statePath: (key: string) => string[] } =
  await import("data:text/javascript;base64," + Buffer.from(moduleFile.contents).toString("base64"));
assert.deepEqual(paths.statePath("reader-progress.json"), ["sandboxes", "feed-reader", "business", "reader-progress.json"]);
const titlesKey = "reader-titles.json";
assert.deepEqual(paths.statePath(titlesKey), ["sandboxes", "feed-reader", "business", titlesKey]);
const library = {
  async read(key: string, fallback: null) {
    storageAttempts++;
    paths.statePath(key); // Enforce the real private-state allowlist too.
    return structuredClone(saved.get(key) ?? fallback);
  },
  async store(key: string, value: Position | string) {
    storageAttempts++;
    paths.statePath(key);
    if (rejectCheckpoint) throw new Error("isolated checkpoint write failure");
    saved.set(key, structuredClone(value));
    writes.push(key);
  },
};
const { file, source } = debugBundle("feed-reader");
async function open(feedSource: "local" | "override", articles: Article[]) {
  const initialAttempts = storageAttempts;
  let title: string | null | undefined;
  function checkTemporaryIsolation() {
    if (feedSource === "override") {
      assert.equal(storageAttempts, initialAttempts, "temporary reading must not access persistent checkpoints");
    }
  }
  const operations: unknown[][] = [];
  const context: Record<string, unknown> & {
    __cavettoReceive?: (message: { type: string; value?: unknown }) => string;
    __cavettoDispatchEvent?: (event: { publicId: string; eventType: string }) => void;
    __cavettoTick?: () => void;
  } = { console, setTimeout, clearTimeout, queueMicrotask,
    cavettoEmit(batch: string) { operations.push(...JSON.parse(batch)); } };
  vm.runInNewContext(source, context, {filename: file});
  const { __cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick } = context;
  assert.ok(receive && dispatch && tick);
  const host: {
    updateReader: () => Promise<void>;
    apply: (owner: number, request: unknown) => Promise<void>;
    status: () => string;
    setStatus: (value: string) => void;
  } =
    await vm.runInNewContext("(async () => {\n" +
      block("  function validProgress(", "  if (profile ===") +
      block("  const stateMessage =", "  async function readSelection(") +
      block("  async function apply(owner", "  async function applyImages(") +
      "\nreturn {updateReader, apply, status: () => status, setStatus: value => { status = value; }};})()", {
      entries: new Map(articles.map(reader => [reader.id, {reader}])), feedSource, library,
      workspace: false, task: null, readerSite: undefined,
      async message(index: number, message: { type: string; value: { feed: { titleAnchor: string | null } } }) {
        assert.equal(index, 1);
        assert.equal(message.type, "state");
        title = message.value.feed.titleAnchor;
        receive(message);
      },
      feedRevision: 0, canOpenFeed: false, feedTask: null, opmlTask: null, opmlBusy: false,
      feedStatus: "", boot: {}, canOpenOpml: false, opmlCatalog: {}, opmlPreview: null,
      opmlUnavailable: false, opmlStatus: "", status: "Ready",
    });
  await host.updateReader();
  await tick();
  checkTemporaryIsolation();
  function contains(text: string) {
    return operations.some(op => (op[0] === "text" && op[2] === text)
      || (op[0] === "create" && op[2] === "text" && op[4] === text));
  }
  return {
    contains,
    title: () => title,
    async remember(id: string) {
      await host.apply(1, {action: "title_anchor", id});
      await host.updateReader();
      checkTemporaryIsolation();
    },
    status: host.status,
    setStatus: host.setStatus,
    resumeAvailable: operations.some(op => op[0] === "attr" && op[2] === "id" && op[3] === "article-resume"),
    async click(publicId: string, expected: Position) {
      operations.length = 0;
      dispatch({publicId, eventType: "click"});
      await tick();
      const request: unknown = JSON.parse(receive({type: "drain"}));
      assert.deepEqual(request, {action: "read_progress", ...expected}, publicId);
      await host.apply(1, request);
      await host.updateReader();
      await tick();
      checkTemporaryIsolation();
    },
  };
}
const ordinary = [
  {id: "first", title: "Ordinary first", pages: ["Ordinary first page"]},
  {id: "shared", title: "Ordinary second", pages: ["Ordinary two / 1", "Ordinary two / 2", "Ordinary two / 3"]},
];
// Reuse the ID deliberately, with different text, titles and page count.
const temporary = [
  {id: "first", title: "Temporary first", pages: ["Temporary first page"]},
  {id: "shared", title: "Temporary second", pages: ["Temporary two / 1", "Temporary two / 2", "Temporary two / 3", "Temporary two / 4"]},
];
let reader = await open("local", ordinary);
await reader.click("article-next", {id: "shared", page: 0});
await reader.click("article-page", {id: "shared", page: 1});
assert.ok(reader.contains("Ordinary two / 2"));
reader = await open("override", temporary);
assert.ok(reader.contains("Temporary first page"), "never resume the ordinary source in a temporary feed");
await reader.click("article-next", {id: "shared", page: 0});
await reader.click("article-page", {id: "shared", page: 1});
await reader.click("article-page", {id: "shared", page: 2});
assert.ok(reader.contains("Temporary two / 3"));
reader = await open("local", ordinary);
await reader.click("article-resume", {id: "shared", page: 1});
assert.ok(reader.contains("Ordinary two / 2"));
await reader.click("article-page-prev", {id: "shared", page: 0});
// Web temporary feeds are session-only: reopening starts fresh, without
// reading the ordinary checkpoint or writing a durable session checkpoint.
reader = await open("override", temporary);
assert.equal(reader.resumeAvailable, false);
assert.ok(reader.contains("Temporary first page"));
await reader.click("article-next", {id: "shared", page: 0});
await reader.click("article-page", {id: "shared", page: 1});
assert.ok(reader.contains("Temporary two / 2"));
reader = await open("local", ordinary);
await reader.click("article-resume", {id: "shared", page: 0});
assert.ok(reader.contains("Ordinary two / 1"));
const otherTemporary = temporary.map(article => ({...article,
  title: "Different " + article.title, pages: article.pages.map(text => "Different " + text)}));
reader = await open("override", otherTemporary);
assert.equal(reader.resumeAvailable, false, "different temporary source must not inherit another cursor");
assert.ok(reader.contains("Different Temporary first page"));
await reader.click("article-next", {id: "shared", page: 0});
await reader.click("article-page", {id: "shared", page: 1});
assert.ok(reader.contains("Different Temporary two / 2"));
assert.deepEqual(saved.get("reader-progress.json"), {id: "shared", page: 0});
assert.deepEqual(Array.from(saved.keys()), ["reader-progress.json"]);
assert.ok(writes.length > 0 && writes.every(key => key === "reader-progress.json"));

reader = await open("local", ordinary);
assert.equal(reader.title(), null);
await reader.remember("first");
assert.equal(saved.get(titlesKey), "first");
const checkpointCount = writes.length;
await reader.remember("first");
await reader.remember("gone");
assert.equal(writes.length, checkpointCount, "unchanged and stale ranges must not rewrite the checkpoint");
reader = await open("override", temporary);
assert.equal(reader.title(), null);
await reader.remember("shared");
assert.equal(reader.title(), "shared");
assert.equal((await open("override", temporary)).title(), null);
assert.equal((await open("local", ordinary)).title(), "first");
assert.equal((await open("local", ordinary.slice(1))).title(), null);
saved.set(titlesKey, {id: "first", page: 0});
reader = await open("local", ordinary);
assert.equal(reader.title(), null, "an article position is not a list anchor");
assert.equal(reader.resumeAvailable, true);
assert.deepEqual(saved.get("reader-progress.json"), {id: "shared", page: 0});
console.log("Reader ordinary progress isolated from session-only temporary sources in both directions (compiled/module checks)");

// L33: use a fresh isolated checkpoint store, never an existing user library.
saved.clear();
writes.length = 0;
const retryArticles = [{id: "retry", title: "Three pages", pages: [
  "Retry first page", "Retry second page", "Retry third page",
]}];
reader = await open("local", retryArticles);
rejectCheckpoint = true;
await reader.click("article-page", {id: "retry", page: 1});
assert.ok(reader.contains("Retry second page"));
assert.equal(reader.status(), "Could not save the reading position.");
assert.equal(saved.has("reader-progress.json"), false, "failed page must not create a checkpoint");
rejectCheckpoint = false;
await reader.click("article-page", {id: "retry", page: 2});
assert.ok(reader.contains("Retry third page"));
assert.equal(reader.status(), "Ready", "successful retry clears its own stale warning");
assert.deepEqual(saved.get("reader-progress.json"), {id: "retry", page: 2});
reader = await open("local", retryArticles);
assert.equal(reader.resumeAvailable, true);
await reader.click("article-resume", {id: "retry", page: 2});
assert.ok(reader.contains("Retry third page"), "Continue must reopen the exact third page");
for (const message of [
  "Access revoked. Previously saved copies are unchanged.",
  "Already exists. Existing file unchanged.",
  "Cannot update the board. Check storage access.",
]) {
  reader.setStatus(message); // Isolated Host status fixture, not a permission change.
  await reader.click("article-page-prev", {id: "retry", page: 1});
  assert.equal(reader.status(), message, "progress success must preserve unrelated feedback");
  await reader.click("article-page", {id: "retry", page: 2});
  assert.equal(reader.status(), message);
}
console.log("Reader failed page-two checkpoint, page-three retry/Continue and unrelated status preservation passed (compiled/module checks)");
