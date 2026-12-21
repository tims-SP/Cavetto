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
async function send(publicId: string, eventType = "click", value?: unknown, expected: unknown = null) {
  ops.length = 0;
  dispatch!({ publicId, eventType, value, inputEpoch: 1 });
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
console.log("Reader title viewport checks passed");
