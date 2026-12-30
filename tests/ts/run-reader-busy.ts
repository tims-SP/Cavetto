// Spec: docs/product/features/FTR-ECO-003-article-save.md
// Compiled Reader input/Scene contract only, not a native save or picker run.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";
const {file, source} = debugBundle("feed-reader");
const operations: unknown[][] = [];
const attributes = new Map<number, Map<string, unknown>>();
const context: Record<string, unknown> & {
  __cavettoReceive?: (message: {type: string; value?: unknown}) => string;
  __cavettoDispatchEvent?: (event: {publicId: string; eventType: string; targetNodeId?: number}) => void;
  __cavettoTick?: () => void;
} = {console, setTimeout, clearTimeout, queueMicrotask,
  cavettoEmit(batch: string) {
    const ops: unknown[][] = JSON.parse(batch);
    operations.push(...ops);
    for (const op of ops) {
      if (op[0] === "attr" && typeof op[1] === "number" && typeof op[2] === "string") {
        const values = attributes.get(op[1]) ?? new Map<string, unknown>();
        values.set(op[2], op[3]); attributes.set(op[1], values);
      } else if (op[0] === "remove" && typeof op[2] === "number") attributes.delete(op[2]);
    }
  },
};
vm.runInNewContext(source, context, {filename: file});
const {__cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick} = context;
assert.ok(receive && dispatch && tick);
const articles = [{id: "kept", title: "Original article", pages: ["Original page"]}];
const feed = {source: "local", revision: 4, canOpen: true, pending: false, saveBusy: false};
async function update(patch: Record<string, unknown> = {}) {
  operations.length = 0;
  receive!({type: "state", value: {articles, feed: {...feed, ...patch}}});
  await tick!();
}
async function click(publicId: string, expected: unknown = null, targetNodeId?: number) {
  operations.length = 0;
  dispatch!({publicId, eventType: "click", ...(targetNodeId === undefined ? {} : {targetNodeId})});
  await tick!();
  assert.deepEqual(JSON.parse(receive!({type: "drain"})), expected, publicId);
}
function node(id: string) {
  const entry = Array.from(attributes).find(([, value]) => value.get("id") === id);
  assert.ok(entry, id); return entry;
}
await update();
const [body] = node("article-body");
await click("reader-source-menu");
assert.notEqual(node("reader-open-feed")[1].get("disabled"), true);
await update({saveBusy: true});
assert.equal(node("reader-open-feed")[1].get("disabled"), true, "save must visibly disable source selection");
await click("reader-open-feed");
assert.equal(node("article-body")[0], body, "saving must not replace the current reading body");
await update();
assert.notEqual(node("reader-open-feed")[1].get("disabled"), true, "save completion restores entry");
await click("reader-open-feed", {action: "open_feed"});
await update({pending: true});
assert.equal(node("reader-open-feed")[1].get("disabled"), true);
await click("reader-open-feed");
await update({status: "Selection cancelled. Your reading list is unchanged."});
assert.equal(node("article-body")[0], body, "cancel must retain the same source body identity");
assert.notEqual(node("reader-open-feed")[1].get("disabled"), true);
await click("reader-open-feed", {action: "open_feed"});
// Host state can arrive after a press but before the next Solid tick.
const [pressed] = node("reader-open-feed");
for (const patch of [{saveBusy: true}, {pending: true}]) {
  receive({type: "state", value: {articles, feed: {...feed, ...patch}}});
  await click("reader-open-feed", null, pressed);
  assert.equal(node("reader-open-feed")[1].get("disabled"), true);
  assert.equal(node("article-body")[0], body);
  await update();
  await click("reader-open-feed", {action: "open_feed"}, pressed);
}
receive({type: "state", value: {articles, feed: {...feed, canOpen: false}}});
await click("reader-open-feed", null, pressed);
await update({canOpen: false, saveBusy: true});
await update({canOpen: false});
assert.ok(!Array.from(attributes.values()).some(value => value.get("id") === "reader-open-feed"),
  "finishing a save must not grant source permission");
console.log("Reader save busy, completion, chooser cancel and permission preservation passed (compiled component)");
