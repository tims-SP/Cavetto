// Spec: docs/product/features/FTR-ECO-003-article-save.md
// Scene identity checks only; OS selection and clipboard require a real Host.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("feed-reader");
const ops: unknown[][] = [];
const context: Record<string, unknown> & {
  __cavettoReceive?: (message: { type: string; value?: unknown }) => string;
  __cavettoDispatchEvent?: (event: { publicId: string; eventType: string }) => void;
  __cavettoTick?: () => void;
} = {
  console, setTimeout, clearTimeout, queueMicrotask,
  cavettoEmit(batch: string) { ops.push(...JSON.parse(batch)); },
};
vm.runInNewContext(source, context, { filename: file });
const { __cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick } = context;
assert.ok(receive && dispatch && tick);
const articles = [
  { id: "a", title: "First", pages: ["Same body", "Same body"] },
  { id: "b", title: "Second", pages: ["Same body", "Same body"] },
];
const payload = (revision: number) => ({ articles, feed: { source: "local", revision, canOpen: true, pending: false } });
async function state(revision: number) {
  ops.length = 0;
  receive!({ type: "state", value: payload(revision) });
  await tick!();
}
function body(publicId = "article-body") {
  const id = ops.find(op => op[0] === "attr" && op[2] === "id" && op[3] === publicId)?.[1];
  assert.equal(typeof id, "number", "new body identity");
  assert.ok(ops.some(op => op[0] === "attr" && op[1] === id && op[2] === "selectable" && op[3] === true));
  return id;
}
function replaced(previous: unknown, publicId = "article-body") {
  assert.ok(ops.some(op => op[0] === "remove" && op[2] === previous), "retire old selection node");
  const next = body(publicId);
  assert.notEqual(next, previous);
  return next;
}
async function click(publicId: string) {
  ops.length = 0;
  dispatch!({ publicId, eventType: "click" });
  await tick!();
}
await state(1);
let current = body();
await state(1);
assert.ok(!ops.some(op => op[0] === "remove" && op[2] === current), "unchanged echo preserves selection");
await click("article-next");
current = replaced(current);
await click("article-page");
current = replaced(current);
await state(2);
current = replaced(current);
await state(2);
assert.ok(!ops.some(op => op[0] === "remove" && op[2] === current), "stable source preserves selection");

const savedBody = "reader-online-article-body";
const subscription = async (revision: number) => {
  const url = "https://example.invalid/news";
  const registration = { sourceId: "north", url };
  const snapshot = { version: 1, url, revision, articles };
  const feed = {
    ...payload(2).feed,
    opml: { available: true, catalog: { version: 1, entries: [{ url, title: "News", folder: "" }] } },
    resourceReview: { version: 1, sources: [{ ...registration, phase: "idle" }] },
    resourceRecords: { version: 1, entries: [{ ...registration, site: "allowed", snapshot }] },
  };
  ops.length = 0;
  receive({ type: "state", value: { articles, feed } });
  await tick();
};
await subscription(1);
await click("reader-source-menu");
await click("reader-online-north-read-saved");
current = body(savedBody);
await click("reader-online-next-article");
current = replaced(current, savedBody);
await click("reader-online-next-page");
current = replaced(current, savedBody);
await subscription(1);
assert.ok(!ops.some(op => (op[0] === "remove" && op[2] === current)
  || (op[0] === "attr" && op[2] === "id" && op[3] === savedBody)), "saved article echo preserves selection");
await subscription(2);
assert.notEqual(body(savedBody), current, "new saved revision retires selection");
console.log("Reader body identity: article, page, source invalidation and stable echoes passed (no OS clipboard claim)");
