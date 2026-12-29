// Spec: docs/product/features/FTR-ECO-003-article-save.md, docs/design-system/INTERACTION_MODEL.md
// Check the compiled Reader's focus handoff structure. Actual focus requires a Rune window.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("feed-reader");
const ops: unknown[][] = [];
const context: Record<string, unknown> & {
  __cavettoReceive?: (message: { type: string; value?: unknown }) => string;
  __cavettoDispatchEvent?: (event: { publicId: string; eventType: string; value?: string; inputEpoch?: number }) => void;
  __cavettoTick?: () => void;
} = {
  console, setTimeout, clearTimeout, queueMicrotask,
  cavettoEmit(batch: string) {
    const data: unknown = JSON.parse(batch);
    assert.ok(Array.isArray(data) && data.every(Array.isArray));
    ops.push(...data);
  },
};
vm.runInNewContext(source, context, { filename: file });
const { __cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick } = context;
assert.ok(receive && dispatch && tick);
receive({ type: "state", value: { trackProgress: true, articles: [
  { id: "a", title: "Harbor", pages: ["Ships in the harbor"] },
  { id: "b", title: "River", pages: ["Ships in the river"] },
] } });
await tick();

function node(name: string) {
  const id = ops.find(op => op[0] === "attr" && op[2] === "id" && op[3] === name)?.[1];
  assert.ok(typeof id === "number", name);
  return id;
}
const parent = (id: unknown) => ops.find(op => op[0] === "insert" && op[2] === id)?.[1];
const field = node("passage-search");
const find = node("article-find");
const row = parent(find);
assert.ok(typeof row === "number" && parent(parent(field)) === row);
let epoch = 0;
const send = async (publicId: string, value?: string, expected: unknown = null) => {
  ops.length = 0;
  dispatch(value === undefined ? { publicId, eventType: "click" }
    : { publicId, eventType: "input", value, inputEpoch: ++epoch });
  await tick();
  assert.deepEqual(JSON.parse(receive({ type: "drain" })), expected);
  assert.ok(!ops.some(op => op[0] === "remove" && (op[2] === field || op[2] === row)));
  assert.ok(!ops.some(op => op[0] === "create" && op[3] === "overlay_scope"));
};
await send("article-find");
const close = node("article-find");
assert.ok(ops.some(op => op[0] === "remove" && op[2] === find));
assert.equal(parent(close), row);
await send("passage-search", "ships");
assert.ok(ops.some(op => op[0] === "attr" && op[1] === field && op[3] === "ships"));
await send("passage-next", undefined, { action: "read_progress", id: "b", page: 0 });
await send("collect", undefined, { action: "collect", id: "b" });
await send("article-find");
assert.ok(ops.some(op => op[0] === "remove" && op[2] === close));
assert.ok(ops.some(op => op[0] === "attr" && op[1] === field && op[2] === "value" && op[3] === ""));
await send("passage-search", "harbor");
await send("passage-next", undefined, { action: "read_progress", id: "a", page: 0 });
console.log("Reader inline find handoff checks passed");
