// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
// Test the compiled Shell at Rune's existing command event boundary.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

for (const bundle of ["shell", "shell-deck"] as const) {
  const nodes = new Map<number, Record<string, unknown>>();
  const parents = new Map<number, number>();
  let root: number | undefined;
  const { file, source } = debugBundle(bundle);
  const app = vm.createContext({
    console, performance, queueMicrotask, setTimeout, clearTimeout,
    cavettoEmit(batch: string) {
      for (const [op, id, key, value] of JSON.parse(batch)) {
        if (op === "create") {
          root ??= id;
          nodes.set(id, {});
        } else if (op === "attr") {
          const attrs = nodes.get(id);
          assert.ok(attrs);
          attrs[key] = value;
        } else if (op === "insert") parents.set(key, id);
        else if (op === "remove") parents.delete(key);
      }
    },
  });
  vm.runInContext(source, app, { filename: file });
  const live = () => [...nodes].filter(([id]) => {
    for (let parent = parents.get(id); parent !== undefined; parent = parents.get(id)) id = parent;
    return id === root;
  }).map(([, attrs]) => attrs);
  const byId = (name: string) => live().find(attrs => attrs.id === name);
  const active = () => live().filter(attrs => attrs.selected === true && String(attrs.id).startsWith("find-"))
    .map(attrs => attrs.id);
  const drain = () => JSON.parse(app.__cavettoReceive({ type: "drain" }));
  const send = (publicId: string, eventType: string, detail: Record<string, unknown>) => {
    assert.equal(app.__cavettoDispatchEvent({ publicId, eventType, ...detail }), true, `${bundle}: ${publicId} ${eventType}`);
  };
  const step = (publicId: string, eventType: string, detail: Record<string, unknown> = {}, expected: unknown = null) => {
    send(publicId, eventType, detail);
    app.__cavettoTick();
    assert.deepEqual(drain(), expected);
    assert.equal(drain(), null);
  };
  const key = (key: string, expected?: unknown) => step("find-input", "command", { key }, expected);
  let inputEpoch = 0;
  const type = (value: string) => step("find-input", "input", { value, inputEpoch: ++inputEpoch });
  const requestFind = (revision: number, findRequest = true, board = true, books = false) => {
    app.__cavettoReceive({ type: "state", value: {
      selected: "home", skin: bundle === "shell" ? "columns" : "deck",
      workspace: { section: "home", platform: "linux", theme: "dark", managerAvailable: true, revision,
        findRequest, apps: [{ name: "reader", running: true }, { name: "board", running: board },
          { name: "books", running: books }] },
    } });
    app.__cavettoTick();
    assert.equal(drain(), null);
  };

  requestFind(1, false);
  requestFind(2);
  assert.equal(byId("find-input")?.["data-command-input"], true, "Rune command opt-in");
  assert.equal(byId("find-input")?.autoFocus, true);
  type("reader");
  assert.deepEqual(active(), ["find-reader"]);
  assert.equal(byId("find-results")?.role, "listbox");
  assert.equal(byId("find-reader")?.role, "option");
  key("down");
  key("enter", { action: "reader" });
  assert.equal(byId("workspace-search"), undefined);
  requestFind(2);
  assert.equal(byId("find-input"), undefined, "replayed shortcut must not reopen Find");

  requestFind(3);
  type("r");
  assert.deepEqual(active(), ["find-control"]);
  key("up");
  assert.deepEqual(active(), ["find-board"]);
  key("down");
  assert.deepEqual(active(), ["find-control"]);
  key("down");
  assert.deepEqual(active(), ["find-reader"]);
  key("enter", { action: "reader" });
  assert.equal(byId("workspace-search"), undefined);

  requestFind(4);
  type("a");
  key("down");
  assert.deepEqual(active(), ["find-activity"]);
  type("reader");
  assert.deepEqual(active(), ["find-reader"], "typing resets selection to a current result");
  type("nonexistent");
  assert.ok(byId("find-empty") && byId("find-installed"));
  key("down");
  key("up");
  key("enter");
  assert.deepEqual(active(), []);
  assert.ok(byId("find-input"), "no built-in hit cannot confirm installed-app search");
  key("escape");
  assert.equal(byId("workspace-search"), undefined);

  requestFind(5);
  assert.equal(byId("find-input")?.value, "");
  type("reader");
  step("find-reader", "click", {}, { action: "reader" });
  assert.equal(byId("workspace-search"), undefined, "ordinary activation still exits Find");
  requestFind(6);
  step("workspace-search", "dismiss");
  assert.equal(byId("workspace-search"), undefined);

  requestFind(7);
  type("r");
  key("up");
  assert.deepEqual(active(), ["find-board"]);
  requestFind(8, false, false);
  assert.deepEqual(active(), [], "a disappeared choice must not become Control");
  assert.equal(byId("find-unavailable")?.role, "status");
  key("enter");
  assert.ok(byId("find-input"));
  requestFind(9, false);
  assert.equal(byId("find-unavailable"), undefined);
  assert.deepEqual(active(), ["find-board"]);
  requestFind(10, false, false);
  key("down");
  assert.deepEqual(active(), ["find-control"]);
  key("enter", { action: "workspace", section: "control" });

  requestFind(11);
  type("ar");
  assert.deepEqual(active(), ["find-board"]);
  requestFind(12, false, false);
  key("enter");
  assert.ok(byId("find-input"));
  type("a");
  assert.deepEqual(active(), ["find-apps"]);
  key("escape");

  requestFind(13, true, false);
  assert.deepEqual(active(), ["find-home"], "a new dialog starts at Home");
  type("b");
  assert.ok(byId("find-empty"));
  requestFind(14, false);
  assert.ok(byId("find-board"));
  assert.equal(byId("find-unavailable")?.role, "status");
  assert.deepEqual(active(), [], "a result arriving after no matches requires a choice");
  requestFind(15, false, false, true);
  assert.ok(byId("find-books"));
  key("enter");
  assert.ok(byId("find-input"));
  key("down");
  assert.deepEqual(active(), ["find-books"]);
  key("enter", { action: "books" });

  // Queue edits and commands without a tick between them. The same input owns the sequence.
  const edit = (value: string) => send("find-input", "input", { value, inputEpoch: ++inputEpoch });
  requestFind(16);
  edit("reader");
  key("enter", { action: "reader" });
  requestFind(17);
  type("r");
  const editor = byId("find-input");
  send("find-input", "command", { key: "down" });
  key("down");
  assert.deepEqual(active(), ["find-board"]);
  assert.equal(byId("find-input"), editor);
  send("find-input", "command", { key: "escape" });
  key("enter");
  assert.equal(byId("workspace-search"), undefined);
  requestFind(18);
  edit("reader");
  type("");
  assert.deepEqual(active(), ["find-home"]);
  type("reader");
  edit("board");
  step("find-reader", "click");
  assert.deepEqual(active(), ["find-board"]);
  edit("");
  step("find-installed", "click");
  assert.equal(byId("find-input")?.value, "");
  key("enter", { action: "workspace", section: "home" });

  requestFind(19);
  type("r");
  assert.deepEqual(active(), ["find-control"]);
  step("find-reader", "focus");
  assert.deepEqual(active(), ["find-reader"], "Tab updates the highlighted result without opening it");
  // Returning to the query keeps the last focused result for Enter.
  key("enter", { action: "reader" });

  requestFind(20);
  type("r");
  send("find-reader", "focus", {});
  step("find-reader", "click", {}, { action: "reader" });
  requestFind(21);
  type("r");
  edit("board");
  step("find-reader", "focus");
  assert.deepEqual(active(), ["find-board"], "a filtered result cannot take the highlight");
  key("enter", { action: "board" });
}

console.log("WORKSPACE_FIND_KEYS_OK: shell and shell-deck");
