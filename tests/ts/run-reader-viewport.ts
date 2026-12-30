// Spec: docs/product/features/FTR-ECO-003-article-save.md
// Exercise the compiled Reader through its actual Scene and drain hooks.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("feed-reader");
const ops: unknown[][] = [];
const context = {
  console, setTimeout, clearTimeout, queueMicrotask,
  cavettoEmit: (batch: string) => ops.push(...JSON.parse(batch)),
} as {
  __cavettoReceive?: (message: { type: string; value?: unknown }) => string;
  __cavettoDispatchEvent?: (event: { publicId: string; eventType: string; value?: unknown; inputEpoch?: number }) => void;
  __cavettoTick?: () => void;
} & Record<string, unknown>;
vm.runInNewContext(source, context, { filename: file });
const { __cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick } = context;
assert.ok(receive && dispatch && tick);
const articles = Array.from({ length: 12 }, (_, i) => ({
  id: "id-" + i, title: "Station " + i, pages: ["Body " + i],
}));
receive({ type: "state", value: {
  articles, trackProgress: true, feed: { source: "local", titleAnchor: "id-8" },
} });
await tick();
let inputEpoch = 0;
async function send(publicId: string, eventType = "click", value?: unknown, expected: unknown = null) {
  ops.length = 0;
  dispatch!({ publicId, eventType, value, inputEpoch: ++inputEpoch });
  await tick!();
  assert.deepEqual(JSON.parse(receive!({ type: "drain" })), expected, publicId);
}
const range = (visibleStart: number, visibleEnd: number, anchor?: string) =>
  send("article-viewport", "rangechange", { visibleStart, visibleEnd },
    anchor ? { action: "title_anchor", id: anchor } : null);
const reveal = (index: number) =>
  assert.ok(ops.some(op => op[0] === "attr" && op[2] === "scrollToIndex" && op[3] === index), "reveal " + index);
await send("article-titles");
reveal(8);
await range(0, 4); // first layout before reveal
await range(5, 9);
await range(-1, 4);
await range(3, 13);
await range(7, 12, "id-11");
assert.equal(ops.length, 0, "wheel observations must not republish the scene");
await range(8, 12);
await send("article-later");
assert.equal(ops.length, 0, "do not wrap at the end");
await send("article-earlier");
reveal(4);
await range(4, 8, "id-7");
await send("article-search", "input", "Station 1");
await send("article-clear");
reveal(7);
await range(4, 8);
await send("article-titles");
await send("article-titles");
reveal(7);
await range(4, 8);
await send("collect", "click", undefined, { action: "collect", id: "id-0" });
await send("article-pick-6", "click", undefined, { action: "read_progress", id: "id-6", page: 0 });
await send("article-next", "click", undefined, { action: "read_progress", id: "id-7", page: 0 });
await send("article-next", "click", undefined, { action: "read_progress", id: "id-8", page: 0 });
reveal(8);
// Reverse wheel observations must replace the remembered range without
// selecting an article. Clearing a filter and reopening restore that range.
await range(5, 9, "id-8");
await range(2, 6, "id-5");
assert.equal(ops.length, 0, "reverse wheel must not republish the scene");
await send("article-search", "input", "Station 11");
await send("article-clear");
reveal(5);
await range(2, 6);
await range(0, 4, "id-0");
await send("article-titles");
await send("article-titles");
reveal(0);
await range(0, 4);
await send("article-earlier");
assert.equal(ops.length, 0, "do not wrap at the beginning");
await send("article-later");
reveal(7);
await range(4, 8, "id-7");
await send("article-earlier");
reveal(0);
await range(0, 4, "id-0");
await send("article-search", "input", "No matching station");
await send("article-clear");
reveal(0);
await range(0, 4);
await send("collect", "click", undefined, { action: "collect", id: "id-8" });
// A source can shrink between a keyboard reveal and its first range event.
await send("article-pick-0", "click", undefined, { action: "read_progress", id: "id-0", page: 0 });
await send("article-later");
reveal(7);
ops.length = 0;
receive({ type: "state", value: {
  articles: articles.slice(0, 6), trackProgress: true, feed: { source: "local", titleAnchor: "id-0" },
} });
await tick();
assert.equal(JSON.parse(receive({ type: "drain" })), null);
reveal(5);
await range(4, 8);
await range(0, 4);
await range(2, 6, "id-5");
await range(0, 4, "id-0");
await send("collect", "click", undefined, { action: "collect", id: "id-0" });
// A still-visible pick takes priority over the previous, unacknowledged page.
await send("article-later");
reveal(5);
await send("article-pick-2", "click", undefined, { action: "read_progress", id: "id-2", page: 0 });
reveal(2);
await range(3, 6);
assert.equal(ops.length, 0, "ignore the superseded page");
await range(0, 4);
await send("collect", "click", undefined, { action: "collect", id: "id-2" });
console.log("Reader title viewport: 12 titles, reverse ranges, filter clear, reopen and bidirectional controls passed (compiled component only)");
