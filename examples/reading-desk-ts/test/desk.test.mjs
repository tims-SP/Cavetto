import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { createContext, runInContext } from "node:vm";

const source = readFileSync(new URL("../dist/app.debug.js", import.meta.url), "utf8");
const key = "reading-desk";

// Run the actual SDK bundle. Only the host capability and Scene sink are
// provided by the test, so this does not assert physical Rune input or I/O.
function openDesk(store, options = {}) {
  const nodes = new Map();
  const writes = [];
  const context = createContext({
    queueMicrotask,
    cavettoEmit(raw) {
      for (const [op, id, key, value, data] of JSON.parse(raw)) {
        if (op === "create") nodes.set(id, { id, tag: value, attrs: {}, text: data });
        else if (op === "attr") nodes.get(id).attrs[key] = value;
        else if (op === "insert") nodes.get(key).parent = id;
        else if (op === "remove") nodes.get(key).parent = undefined;
        else if (op === "text") nodes.get(id).text = key;
      }
    },
    __cavettoCapabilityCall(capability, action, raw) {
      assert.equal(capability, "storage.app");
      const request = JSON.parse(raw);
      assert.equal(request.key, key);
      if (action === "get") return { key, value: store.get(key) ?? null };
      assert.equal(action, "set");
      writes.push(request.value);
      if (options.denyWrites) return { status: "denied" };
      store.set(key, request.value);
      return { key, ok: true };
    },
  });
  runInContext(source, context);
  function attached(node) {
    while (node?.parent !== undefined) node = nodes.get(node.parent);
    return node?.id === 1;
  }
  function node(publicId) {
    return [...nodes.values()].find(node => node.attrs.id === publicId && attached(node));
  }
  function textOf(node) {
    if (!node) return "";
    return (node.text ?? "") + [...nodes.values()].filter(child => child.parent === node.id)
      .map(textOf).join("");
  }
  function click(publicId, targetNodeId = node(publicId)?.id) {
    assert.notEqual(targetNodeId, undefined, publicId);
    const accepted = context.__cavettoDispatchEvent({
      eventType: "click", phase: "target", publicId, targetNodeId,
    });
    context.__cavettoTick();
    return accepted;
  }
  return { click, node, text: id => textOf(node(id)), writes };
}

test("first frame uses columns and the acknowledged layout and exact collection reopen", () => {
  const store = new Map();
  const first = openDesk(store);
  assert.equal(first.node("desk-columns")?.tag, "row");
  assert.equal(first.node("desk-rows"), undefined);
  assert.equal(first.node("reset")?.attrs.disabled, true);
  for (const id of ["cavetto.board-4", "cavetto.files-4", "cavetto.files-5", "filename"]) {
    assert.equal(first.node(id)?.attrs.disabled, true, id);
    assert.equal(first.click(id), false);
  }
  assert.deepEqual(first.writes, []);
  assert.equal(first.click("cavetto.feed-5"), true);
  assert.match(first.text("desk-article-title"), /hill station/);
  assert.equal(first.click("cavetto.feed-4"), true);
  assert.match(first.text("desk-collected-title"), /hill station/);
  const retiredCollect = first.node("cavetto.feed-4").id;
  assert.equal(first.click("layout"), true);
  assert.equal(first.node("desk-rows")?.tag, "column");
  assert.equal(first.node("desk-columns"), undefined);
  assert.equal(first.click("cavetto.feed-4", retiredCollect), false);
  assert.deepEqual(first.writes, [
    { version: 1, layout: null, collected: "station-v1" },
    { version: 1, layout: "rows", collected: "station-v1" },
  ]);

  const reopened = openDesk(store);
  assert.equal(reopened.node("desk-rows")?.tag, "column");
  assert.match(reopened.text("desk-collected-title"), /hill station/);
  assert.deepEqual(reopened.writes, []);
  assert.equal(reopened.click("reset"), true);
  assert.equal(reopened.node("desk-columns")?.tag, "row");
  assert.equal(reopened.node("reset")?.attrs.disabled, true);

  const reset = openDesk(store);
  assert.equal(reset.node("desk-columns")?.tag, "row");
  assert.match(reset.text("desk-collected-title"), /hill station/);
  assert.deepEqual(reset.writes, []);
});

test("a denied write preserves the last persisted layout and collection", () => {
  const previous = { version: 1, layout: "rows", collected: "station-v1" };
  const store = new Map([[key, previous]]);
  const app = openDesk(store, { denyWrites: true });
  assert.equal(app.click("reset"), true);
  assert.equal(app.node("desk-rows")?.tag, "column");
  assert.match(app.text("desk-status"), /Not saved/);
  assert.equal(app.click("cavetto.feed-4"), true);
  assert.match(app.text("desk-collected-title"), /hill station/);
  assert.deepEqual(store.get(key), previous);
  assert.equal(openDesk(store).node("desk-rows")?.tag, "column");
});

test("unsupported saved state and export controls cannot mutate storage", () => {
  const previous = { version: 2, layout: "rows", collected: "station-v1" };
  const store = new Map([[key, previous]]);
  const app = openDesk(store);
  assert.match(app.text("desk-status"), /could not be read/);
  for (const id of ["layout", "reset", "cavetto.feed-4", "cavetto.board-4", "cavetto.files-4", "cavetto.files-5", "filename"]) {
    assert.equal(app.node(id)?.attrs.disabled, true, id);
    assert.equal(app.click(id), false);
  }
  assert.deepEqual(app.writes, []);
  assert.deepEqual(store.get(key), previous);
});
