/**
 * Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
 * Check the compiled Solid shells and reading surfaces. GPUI presentation and installation
 * authority are tested separately by the native host.
 */
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import vm from "node:vm";

interface ProviderContext {
  __cavettoReceive?: (message: { type: "drain" | "state"; value?: unknown }) => string;
  __cavettoDispatchEvent?: (event: { publicId: string; eventType: "click" }) => void;
  __cavettoTick?: () => void;
}

function provider(bundle: "shell" | "shell-deck" | "feed-reader" | "staging-board") {
  const path = `dist/${bundle}.debug.js`;
  if (!existsSync(path)) {
    execFileSync(process.execPath, ["tools/build.mjs", "--target=" + bundle, "--profile=debug"]);
  }
  const warnings: string[] = [];
  const operations: unknown[][] = [];
  const context: ProviderContext & Record<string, unknown> = {
    console: { ...console, warn: (...args: unknown[]) => warnings.push(args.join(" ")) },
    queueMicrotask,
    setTimeout,
    clearTimeout,
    performance,
    cavettoEmit: (batch: string) => {
      const decoded: unknown = JSON.parse(batch);
      assert.ok(Array.isArray(decoded) && decoded.every(Array.isArray));
      operations.push(...decoded);
    },
  };
  vm.runInNewContext(readFileSync(path, "utf8"), context, { filename: path });
  const { __cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick } = context;
  assert.ok(receive && dispatch && tick, bundle);
  const update = (value: Record<string, unknown>) => {
    operations.length = 0;
    receive({ type: "state", value });
    tick();
  };
  const act = (publicId: string, expected: Record<string, unknown> | null) => {
    operations.length = 0;
    dispatch({ publicId, eventType: "click" });
    tick();
    assert.deepEqual(JSON.parse(receive({ type: "drain" })), expected, publicId);
    assert.equal(JSON.parse(receive({ type: "drain" })), null);
  };
  const created = (id: string) => operations.some(op =>
    op[0] === "attr" && op[2] === "id" && op[3] === id);
  return { operations, warnings, update, act, created };
}

function verify(shell: "shell" | "shell-deck") {
  const { operations, warnings, update, act } = provider(shell);
  const load = (selected: string, extra: Record<string, unknown> = {}) =>
    update({ rail: false, skin: "columns", selected, ...extra });
  const click = (name: string, expected: Record<string, string>) => act("nav-" + name, expected);

  load("reader");
  click("images", { action: "images" });
  load("reader", { unavailable: ["images", "video"], disabled: ["books"] });
  for (const text of ["Install Images", "Install Video", "Enable Books"]) {
    assert.ok(operations.some(op => op[0] === "text" && op[2] === text), text);
  }
  assert.ok(!operations.some(op => op[0] === "motion"), "availability must not restart navigation");
  click("images", { action: "install_bundled", app: "images" });
  click("video", { action: "install_bundled", app: "video" });
  click("books", { action: "enable_bundled", app: "books" });
  load("reader", { failed: ["video"] });
  assert.ok(operations.some(op => op[0] === "text" && op[2] === "Retry Video"));
  click("video", { action: "retry_bundled", app: "video" });

  const deck = shell === "shell-deck";
  const width = deck ? 18 : 34;
  const prefix = deck ? "deck-indicator-" : "indicator-";
  const checkSwitch = (before: string, after: string) => {
    load(after, { unavailable: [], disabled: [] });
    const commands = operations.filter(op => op[0] === "motion");
    assert.equal(commands.length, 2);
    const expected = new Set([prefix + before + "-width", prefix + after + "-width"]);
    for (const [, , command] of commands) {
      assert.ok(typeof command === "object" && command && "track" in command);
      const { track } = command;
      assert.ok(typeof track === "object" && track && "track_id" in track
        && "from" in track && "to" in track && "driver" in track);
      assert.ok(typeof track.track_id === "string" && expected.delete(track.track_id));
      const entered = track.track_id === prefix + after + "-width";
      assert.deepEqual(track.from, { kind: "scalar", value: entered ? 0 : width });
      assert.deepEqual(track.to, { kind: "scalar", value: entered ? width : 0 });
      assert.deepEqual(track.driver, { kind: "tween", duration_ms: deck ? 160 : 180, easing: "ease_out" });
    }
  };
  checkSwitch("reader", "images");
  for (const name of ["images", "books", "video"]) click(name, { action: name });
  checkSwitch("images", "reader");
  assert.deepEqual(warnings, [], shell + " should not read reactive props outside a tracking scope");
}

function verifyReader() {
  const a = { id: "a", title: "First", pages: ["alpha"] };
  const b = { id: "b", title: "Second", pages: ["beta-1", "beta-2"] };
  const { update, act, operations, warnings, created } = provider("feed-reader");
  update({ articles: [a], trackProgress: true, progress: { id: "gone", page: 3 } });
  assert.ok(!created("article-resume") && !created("article-next") && !created("article-prev"));
  update({ articles: [a, b], trackProgress: true, progress: { id: "b", page: 2 } });
  assert.ok(!created("article-resume"));
  update({ articles: [a, b], trackProgress: true, progress: { id: "b", page: 1 } });
  assert.ok(created("article-resume"));
  act("article-resume", { action: "read_progress", id: "b", page: 1 });
  assert.ok(operations.some(op => op[0] === "text" && op[2] === "beta-2"));
  act("article-page-prev", { action: "read_progress", id: "b", page: 0 });
  act("article-page", { action: "read_progress", id: "b", page: 1 });
  act("article-next", { action: "read_progress", id: "a", page: 0 });
  act("collect", { action: "collect", id: "a" });
  assert.deepEqual(warnings, []);
  // Older hosts do not understand a checkpoint request.
  const legacy = provider("feed-reader");
  legacy.update({ articles: [a, b] });
  legacy.act("article-next", null);
  legacy.act("collect", { action: "collect", id: "b" });
}

function verifyBoard() {
  const { update, act, warnings, created } = provider("staging-board");
  update({ unavailable: true, items: [] });
  assert.ok(created("board-retry") && !created("save-as"));
  act("board-retry", { action: "retry_board" });
  const first = { id: "a", title: "First" };
  const second = { id: "b", title: "Second" };
  update({ items: [first] });
  assert.ok(!created("board-next") && !created("board-prev"));
  act("save-as", { action: "save_as", id: "a" });
  update({ items: [first, second] });
  act("board-next", null);
  act("save-as", { action: "save_as", id: "b" });
  act("board-prev", null);
  act("board-remove", { action: "remove", id: "a" });
  update({ items: [second] });
  act("save-as", { action: "save_as", id: "b" });
  assert.deepEqual(warnings, []);
}

verifyReader();
verifyBoard();
verify("shell");
verify("shell-deck");
console.log("FOUNDATION_SHELL_NAVIGATION_OK");
