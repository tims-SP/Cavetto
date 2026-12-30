/**
 * Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
 * Check the compiled Solid shells and reading surfaces. Rune presentation and installation
 * authority are tested separately by the native host.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { debugBundle } from "./foundation-bundle.js";
import vm from "node:vm";

interface ProviderContext {
  __cavettoReceive?: (message: { type: "drain" | "state"; value?: unknown }) => string;
  __cavettoDispatchEvent?: (event: {
    publicId: string; targetNodeId?: number | undefined; eventType: "click" | "input"; value?: string; inputEpoch?: number;
  }) => void;
  __cavettoTick?: () => void;
}

function provider(bundle: "shell" | "shell-deck" | "feed-reader" | "staging-board" | "home" | "file-manager") {
  const { file, source } = debugBundle(bundle);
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
  vm.runInNewContext(source, context, { filename: file });
  const { __cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick } = context;
  assert.ok(receive && dispatch && tick, bundle);
  const update = (value: Record<string, unknown>) => {
    operations.length = 0;
    receive({ type: "state", value });
    tick();
  };
  const act = (publicId: string, expected: Record<string, unknown> | null, targetNodeId?: number) => {
    operations.length = 0;
    dispatch({ publicId, eventType: "click", targetNodeId });
    tick();
    assert.deepEqual(JSON.parse(receive({ type: "drain" })), expected, publicId);
    assert.equal(JSON.parse(receive({ type: "drain" })), null);
  };
  const created = (id: string) => operations.some(op =>
    op[0] === "attr" && op[2] === "id" && op[3] === id);
  const target = (id: string) => {
    const node = operations.find(op => op[0] === "attr" && op[2] === "id" && op[3] === id)?.[1];
    assert.ok(typeof node === "number", id);
    return node;
  };
  const input = (publicId: string, value: string, inputEpoch: number) => {
    operations.length = 0;
    dispatch({ publicId, eventType: "input", value, inputEpoch });
    tick();
    assert.equal(JSON.parse(receive({ type: "drain" })), null);
  };
  const contains = (text: string) => operations.some(op => (
    (op[0] === "text" && op[2] === text)
    || (op[0] === "create" && op[2] === "text" && op[4] === text)
  ));
  return { operations, warnings, update, act, created, input, contains, target, dispatch, receive };
}

function verify(shell: "shell" | "shell-deck") {
  const { operations, warnings, update, act, contains, target, created } = provider(shell);
  const homeWorkspace = target("shell-workspace");
  const load = (selected: string, extra: Record<string, unknown> = {}) =>
    update({ rail: false, skin: "columns", selected, ...extra });
  const click = (name: string, expected: Record<string, string>) => act("nav-" + name, expected);

  load("reader");
  const workspace = target("shell-workspace");
  assert.notEqual(workspace, homeWorkspace);
  const original = target("nav-images");
  click("images", { action: "images" });
  load("reader", { unavailable: ["images", "video"], disabled: ["books"] });
  for (const text of ["Install Images", "Install Video", "Enable Books"]) {
    assert.ok(contains(text), text);
  }
  assert.ok(!operations.some(op => op[0] === "motion"), "availability must not restart navigation");
  const install = target("nav-images");
  const enable = target("nav-books");
  assert.notEqual(original, install);
  act("nav-images", null, original);
  // Unrelated refreshes keep the same button, including a pending press.
  load("reader", { unavailable: ["images", "video"], disabled: ["books"], status: "Ready" });
  act("nav-images", { action: "install_bundled", app: "images" }, install);
  click("images", { action: "install_bundled", app: "images" });
  click("video", { action: "install_bundled", app: "video" });
  click("books", { action: "enable_bundled", app: "books" });
  load("reader", { failed: ["video"] });
  assert.ok(contains("Retry Video"));
  const retry = target("nav-video");
  act("nav-images", null, original);
  act("nav-images", null, install);
  act("nav-books", null, enable);
  click("video", { action: "retry_bundled", app: "video" });
  load("reader");
  act("nav-video", null, retry);
  click("video", { action: "video" });

  const deck = shell === "shell-deck";
  const width = deck ? 18 : 34;
  const prefix = deck ? "deck-indicator-" : "indicator-";
  const checkSwitch = (before: string, after: string) => {
    load(after, { unavailable: [], disabled: [] });
    assert.ok(created("app-surface"), "each destination starts with its own scroll position");
    assert.equal(created("aux-surface"), deck);
    assert.equal(created("shell-workspace"), deck, "only a scrollable row resets on app changes");
    assert.ok(!created("shell-nav"), "navigation must keep its focus and animation state");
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
  load("reader", { disabled: ["video"] });
  assert.ok(!created("app-surface") && !created("aux-surface"), "same destination retains scroll");
  if (!deck) {
    // With a vertical rail a retained height=0 hides the entire app. Only
    // the container's main axis can use a zero flex basis.
    for (const rail of [true, false]) {
      load("reader", { rail });
      const dimensions: Record<string, unknown> = Object.fromEntries(operations.filter(op =>
        op[0] === "attr" && op[1] === workspace && (op[2] === "height" || op[2] === "width")
      ).map(op => [String(op[2]), op[3]]));
      assert.deepEqual(dimensions, rail ? { width: 0, height: null } : { width: null, height: 0 });
      assert.ok(!operations.some(op => op[0] === "motion"));
      click("files", { action: "files" });
    }
  }
  load("home");
  assert.ok(created("shell-workspace"), "Home starts at the top of its own canvas");
  load("home", { status: "Updated" });
  assert.ok(!created("shell-workspace"), "Home updates retain its scroll");
  load("files");
  assert.ok(created("shell-workspace"), "Files starts without Home's outer scroll");
  load("files", { status: "Updated" });
  assert.ok(!created("shell-workspace") && !created("app-surface"));
  load("files", { skin: "deck" });
  load("reader", { skin: "deck" });
  assert.ok(created("shell-workspace") && created("app-surface") && created("aux-surface"));
  assert.ok(!created("shell-nav"));
  load("reader", { skin: "deck", status: "Updated" });
  assert.ok(!created("shell-workspace") && !created("app-surface") && !created("aux-surface"));
  assert.deepEqual(warnings, [], shell + " should not read reactive props outside a tracking scope");
}

function verifyReader() {
  const a = { id: "a", title: "First", pages: ["alpha"] };
  const b = { id: "b", title: "Second", pages: ["beta-1", "beta-2"] };
  const { update, act, operations, warnings, created } = provider("feed-reader");
  update({ articles: [a], trackProgress: true, progress: { id: "gone", page: 3 } });
  assert.ok(!created("article-resume") && !created("article-next") && !created("article-prev"));
  const oldBody = operations.find(op => op[0] === "attr" && op[2] === "id" && op[3] === "article-body")?.[1];
  assert.equal(typeof oldBody, "number");
  update({ articles: [a, b], trackProgress: true, progress: { id: "b", page: 2 } });
  assert.ok(!created("article-resume"));
  update({ articles: [a, b], trackProgress: true, progress: { id: "b", page: 1 } });
  assert.ok(created("article-resume"));
  act("article-resume", { action: "read_progress", id: "b", page: 1 });
  const newBody = operations.find(op => op[0] === "attr" && op[2] === "id" && op[3] === "article-body")?.[1];
  assert.equal(typeof newBody, "number");
  assert.notEqual(newBody, oldBody, "Resume must create a new body selection identity");
  assert.ok(operations.some(op => op[0] === "remove" && op[2] === oldBody), "retire the old selection node");
  assert.ok(operations.some(op => op[0] === "attr" && op[1] === newBody && op[2] === "selectable" && op[3] === true));
  const text = operations.find(op => op[0] === "create" && op[2] === "text" && op[4] === "beta-2")?.[1];
  assert.equal(typeof text, "number");
  assert.ok(operations.some(op => op[0] === "insert" && op[1] === newBody && op[2] === text),
    "the new active body must contain the exact resumed page");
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
  assert.ok(!legacy.created("reader-open-feed"));
  const updated = provider("feed-reader");
  const initial = { source: "local", revision: 1, canOpen: true, pending: false };
  const c = { id: "c", title: "Third", pages: ["gamma"] };
  updated.update({ articles: [a, b], feed: initial, trackProgress: true });
  // Even an implicit first article is pinned until a deliberate move.
  updated.update({ articles: [c, a, b], feed: initial, trackProgress: true });
  updated.act("collect", { action: "collect", id: "a" });
  updated.act("article-next", { action: "read_progress", id: "b", page: 0 });
  updated.act("article-page", { action: "read_progress", id: "b", page: 1 });
  updated.update({ articles: [b, c, a], feed: initial, trackProgress: true });
  updated.act("collect", { action: "collect", id: "b" });
  updated.act("article-page-prev", { action: "read_progress", id: "b", page: 0 });
  updated.update({ articles: [c, a], feed: initial, trackProgress: true });
  assert.ok(updated.created("article-missing"));
  updated.act("collect", null);
  updated.update({ articles: [b, c, a], feed: initial, trackProgress: true });
  updated.act("collect", null);
  updated.act("article-open-first", { action: "read_progress", id: "b", page: 0 });
  updated.update({ articles: [a, { ...b, pages: ["changed"] }], feed: initial, trackProgress: true });
  updated.act("collect", null);
  updated.act("article-open-first", { action: "read_progress", id: "a", page: 0 });
  // Opening a different local source resets even when it reuses the same IDs.
  updated.update({ articles: [c, a, b], feed: { ...initial, revision: 2 }, trackProgress: true });
  updated.act("collect", { action: "collect", id: "c" });
  updated.update({ articles: [a, b, c], feed: { ...initial, revision: 3 }, trackProgress: true });
  updated.act("collect", { action: "collect", id: "a" });
  updated.update({ articles: [a, b, a], feed: { ...initial, revision: 3 }, trackProgress: true });
  assert.ok(updated.created("article-missing"));
  updated.act("collect", null);
  updated.act("article-open-first", { action: "read_progress", id: "b", page: 0 });
  updated.act("collect", { action: "collect", id: "b" });
  updated.update({ articles: [a, b, a, c], feed: { ...initial, revision: 3 }, trackProgress: true });
  updated.act("article-next", { action: "read_progress", id: "c", page: 0 });
  updated.act("article-next", { action: "read_progress", id: "b", page: 0 });
  updated.update({ articles: [a, a], feed: { ...initial, revision: 3 }, trackProgress: true });
  assert.ok(updated.created("reader-empty"));
  updated.act("article-open-first", null);
  updated.act("collect", null);
  assert.deepEqual(updated.warnings, []);
  // An unchanged local file can receive a fresh revision from the picker.
  // Reproduce the six-entry Atom flow after returning from Board on page two.
  const retry = provider("feed-reader");
  const articles = Array.from({ length: 6 }, (_, i) => ({
    id: String(i + 1), title: "Field notes", pages: ["Entry " + (i + 1), "End " + (i + 1)],
  }));
  const reading = { articles, feed: initial, trackProgress: true, progress: { id: "5", page: 1 } };
  retry.update({ ...reading, openArticle: "5" });
  assert.ok(retry.contains("End 5"));
  retry.act("reader-source-menu", null);
  retry.act("reader-open-feed", { action: "open_feed" });
  retry.update({ ...reading, feed: { ...initial, pending: true } });
  retry.update({ ...reading, feed: { ...initial, status: "Choose a valid feed." } });
  retry.act("collect", { action: "collect", id: "5" });
  retry.act("reader-open-feed", { action: "open_feed" });
  retry.update({ ...reading, feed: { ...initial, pending: true } });
  const reopened = { ...reading, articles: structuredClone(articles), feed: { ...initial, revision: 2 } };
  retry.update(reopened);
  retry.act("collect", { action: "collect", id: "5" });
  retry.act("article-page-prev", { action: "read_progress", id: "5", page: 0 });
  // An explicit request from Board takes priority. A reused ID with edited
  // pages cannot carry the old cursor into a new document.
  retry.update({ ...reading, openArticle: "3", feed: { ...initial, revision: 3 } });
  retry.act("collect", { action: "collect", id: "3" });
  const edited = articles.map(entry => entry.id === "3" ? { ...entry, pages: ["Edited"] } : entry);
  retry.update({ ...reading, articles: edited, feed: { ...initial, revision: 4 } });
  retry.act("collect", { action: "collect", id: "1" });
  // A new order still starts a fresh reading list. Do not infer identity by title.
  retry.update({ ...reading, articles: edited.slice().reverse(), feed: { ...initial, revision: 5 } });
  retry.act("collect", { action: "collect", id: "6" });
  assert.deepEqual(retry.warnings, []);

  const local = provider("feed-reader");
  const data = { source: "welcome", pending: false, canOpen: true, notice: "Stored locally." };
  local.update({ articles: [a, b], feed: data });
  assert.ok(local.created("reader-source-menu"));
  local.act("article-next", null);
  local.act("reader-source-menu", null);
  assert.ok(local.created("reader-open-feed") && local.contains("Stored locally."));
  local.act("reader-open-feed", { action: "open_feed" });
  local.update({ articles: [a, b], feed: { ...data, pending: true } });
  local.act("reader-open-feed", null);
  local.update({ articles: [a, b], feed: { ...data, status: "Selection cancelled." } });
  assert.ok(local.contains("Selection cancelled."));
  local.act("collect", { action: "collect", id: "b" });
  local.update({ articles: [a, b, { ...b, id: "c" }], feed: { ...data, source: "local" } });
  assert.ok(local.contains("Local feed"));
  local.act("collect", { action: "collect", id: "a" });
  local.update({ articles: [a], feed: { ...data, source: "override" } });
  assert.ok(local.contains("Session feed") && !local.created("reader-open-feed"));
  local.update({ articles: [a, b], feed: { ...data, canOpen: false, upgrade: "available" } });
  assert.ok(local.created("article-titles"));
  local.act("reader-feed-upgrade", { action: "review_feed_update" });
  local.update({ articles: [a, b], feed: { ...data, canOpen: false, upgrade: "confirm" } });
  assert.ok(local.created("reader-feed-policy"));
  local.act("article-find", null);
  local.act("article-titles", null);
  local.act("reader-feed-cancel", { action: "cancel_feed_update" });
  local.act("reader-feed-confirm", { action: "confirm_feed_update" });
  assert.deepEqual(local.warnings, []);
}

function sameTitleActions() {
  const { update, operations, act, contains, warnings } = provider("staging-board");
  const first = { title: "Project log", id: "a".repeat(64), canRead: true };
  const second = { ...first, id: "a".repeat(16) + "b".repeat(48) };
  update({ items: [first, second] });
  const controls = ["board-remove", "save-as", "board-read"].map(id => {
    const handle = operations.find(op => op[0] === "attr" && op[2] === "id" && op[3] === id)?.[1];
    assert.equal(typeof handle, "number");
    return { id, handle: Number(handle) };
  });
  const trigger = controls.find(control => control.id === "save-as")?.handle;
  const wrapper = operations.find(op => op[0] === "insert" && op[2] === trigger)?.[1];
  assert.ok(wrapper && operations.some(op => op[0] === "attr" && op[1] === wrapper &&
    op[2] === "restoreFocus" && op[3] === true));
  act("save-as", { action: "save_as", id: first.id });
  act("board-next", null);
  for (const { id, handle } of controls) act(id, null, handle);
  act("board-remove", { action: "remove", id: second.id });
  act("board-prev", null);
  assert.ok(contains(first.id.slice(0, 17) + " · Project log"));
  act("save-as", null, trigger);
  act("save-as", { action: "save_as", id: first.id });
  act("board-next", null);
  assert.ok(contains(second.id.slice(0, 17) + " · Project log"));
  update({ items: [second] });
  assert.ok(contains("Project log"));
  assert.deepEqual(warnings, []);
}

sameTitleActions();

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

  const readable = { ...first, canRead: true };
  const missing = { id: "b", title: "Article unavailable", canRead: false };
  const third = { ...missing, id: "c" };
  update({ items: [readable, missing, third] });
  act("board-next", null);
  assert.ok(created("board-next-readable"));
  act("board-next-readable", null);
  act("board-read", { action: "read_collected", id: "a" });
  act("board-next", null);
  update({ items: [{ ...missing, id: "a" }, missing, third], saveBlocked: true });
  act("board-next-readable", null);
  update({ items: [readable, { ...second, canRead: true }, third] });
  act("board-read", { action: "read_collected", id: "b" });
  update({ items: [], storageDenied: true, unavailable: true });
  update({ items: [readable, { ...second, canRead: true }, third] });
  act("board-read", { action: "read_collected", id: "b" });
  act("save-as", { action: "save_as", id: "b" });
  const sameTitle = { id: "c", title: "Second", canRead: true };
  const reordered = [sameTitle, readable, { ...second, canRead: true }];
  update({ items: reordered });
  assert.ok(created("board-last-request"), "return to the original digest even after collecting a namesake");
  update({ items: reordered, saveBlocked: true });
  act("board-last-request", null);
  act("board-read", { action: "read_collected", id: "c" });
  update({ items: reordered });
  act("board-last-request", null);
  act("board-read", { action: "read_collected", id: "b" });
  act("board-next", null);
  assert.ok(created("board-last-request"));
  update({ items: [sameTitle, readable] });
  update({ items: reordered });
  assert.ok(!created("board-last-request"), "removing a reference retires its request");
  act("board-last-request", null);
  act("board-read", { action: "read_collected", id: "c" });

  // Recovery can reorder references. Preserve the chosen digest, even if
  // the restored first entry has the same title and the first retry fails.
  const copy = { ...second, canRead: true };
  update({ items: [readable, sameTitle, copy] });
  act("board-prev", null);
  for (let attempt = 0; attempt < 2; attempt++) {
    update({ items: [], unavailable: true });
    act("board-retry", { action: "retry_board" });
  }
  update({ items: [sameTitle, copy] });
  act("board-retry", null);
  act("board-read", { action: "read_collected", id: "b" });
  update({ items: [readable, sameTitle, copy] });
  act("board-read", { action: "read_collected", id: "a" });

  // Never resurrect a choice that was absent in a recovered collection.
  act("board-prev", null);
  update({ items: [], unavailable: true });
  act("board-retry", { action: "retry_board" });
  update({ items: [readable, sameTitle] });
  update({ items: [readable, sameTitle, copy] });
  act("board-read", { action: "read_collected", id: "a" });
  assert.deepEqual(warnings, []);
}

function verifyWorkspace(bundle: "shell" | "shell-deck") {
  const { update, act, input, warnings, created, contains, operations, target, dispatch, receive } = provider(bundle);
  const homeTab = target("nav-home");
  const homeSelected = (selected: boolean) => operations.some(op =>
    op[0] === "attr" && op[1] === homeTab && op[2] === "selected" && op[3] === selected);
  const a = { id: "org.example.notes", label: "Notes", version: 1, publisher: "f".repeat(64),
    digest: "c".repeat(64), capabilities: ["storage.app"], enabled: true };
  const b = { ...a, id: "org.example.calendar", label: "Calendar Café" };
  const paused = { ...a, id: "org.example.paused", enabled: false };
  const unverified = { ...a, id: "org.example.unverified", publisher: null };
  const missing = { ...a, id: "org.example.unconfirmed", digest: null };
  const workspace = {
    platform: "linux", theme: "dark", managerAvailable: true, controlAvailable: false,
    installed: [a, b, paused, unverified, missing], apps: [
      { name: "reader", version: 0, running: true },
      { name: "board", version: 0, running: true, bundled: true },
      { name: "files", version: 7, running: true },
    ],
    tasks: [{ id: "b7651ef9", phase: "saved", bytes: 1234 }], revision: 1, engine: "JavaScript",
  };
  const enter = (section: string, extra = {}) =>
    update({ selected: "home", skin: bundle === "shell" ? "columns" : "deck",
      workspace: { ...workspace, section, ...extra } });
  const navigate = (section: string) => {
    act("nav-" + section, { action: "workspace", section });
    enter(section);
  };
  const pageNode = (section: string) =>
    operations.find(op => op[0] === "attr" && op[2] === "id" && op[3] === "workspace-" + section)?.[1];
  enter("home");
  assert.ok(created("home-runtime") && contains("Linux · JavaScript"));
  assert.ok(contains("3 running") && contains("Unavailable"));
  assert.ok(created("home-activity") && created("home-save-0") && contains("Saved"));
  act("home-activity", { action: "workspace", section: "activity" });
  enter("home", { tasks: null });
  assert.ok(contains("Task history is unavailable."));
  enter("home", { tasks: [] });
  assert.ok(contains("No saves yet."));
  act("home-save-reader", { action: "reader" });
  // An independently authorized save can provide a result without exposing
  // a single row through general history. Do not invent a selectable task.
  for (const [latestSave, label] of [
    [{ status: "saved", bytes: 193 }, "Saved · 193 bytes"],
    [{ status: "unknown" }, "Check Files"],
  ] as const) {
    // Even an overbroad projection must not display a private receipt on Home.
    enter("home", { tasks: [], saveHistoryLimited: true, latestSave });
    assert.ok(contains("Check Activity for the latest result.") && !contains("No saves yet."));
    assert.ok(!contains(label));
    assert.ok(!created("home-save-0") && !contains("Add an article from Reader to your board, then choose Save as."));
    act("home-save-files", { action: "files" });
    enter("activity", { tasks: [], latestSave });
    assert.ok(contains(label) && contains("No other entries to show."));
    assert.ok(!contains("No save tasks in this profile.") && !created("activity-review-board"));
    act("activity-open-files", { action: "files" });
  }
  enter("home", { tasks: null, saveHistoryLimited: true });
  assert.ok(contains("Task history is unavailable.") && !contains("No saves yet."));
  const stopped = workspace.apps.map(app => ({ ...app, running: app.name === "board" }));
  enter("home", { tasks: [], apps: stopped });
  act("home-save-reader", null);
  act("home-save-files", null);
  enter("activity", { apps: stopped, latestSave: { status: "unknown" } });
  assert.ok(created("activity-files-unavailable") && contains("Unverified") && !contains("Check Files"));
  act("activity-open-files", null);
  enter("home", { blockedConnection: "save" });
  assert.ok(created("shell-connections") && contains("Review saving access"));
  const savingAccess = target("shell-connections");
  act("shell-connections", { action: "workspace", section: "apps" });
  enter("home", { blockedConnection: "collect" });
  act("shell-connections", null, savingAccess);
  act("shell-connections", { action: "workspace", section: "apps" });
  enter("apps", { blockedConnection: "save" });
  act("shell-connections", null);
  enter("home", { blockedConnection: "collect" });
  assert.ok(created("shell-connections") && contains("Review sharing access"));
  act("shell-connections", { action: "workspace", section: "apps" });
  // A blocked connection can retain its kind while its app changes.
  const blocked = (selected: string, revision: number) => ({
    selected, skin: bundle === "shell" ? "columns" : "deck",
    workspace: { ...workspace, section: "home", blockedConnection: "collect", revision },
  });
  update(blocked("reader", 2));
  assert.ok(homeSelected(false), "the launcher is not selected while Reader is open");
  const readerReview = target("shell-connections");
  update(blocked("reader", 3));
  act("shell-connections", { action: "workspace", section: "apps" }, readerReview);
  update(blocked("board", 4));
  const boardReview = target("shell-connections");
  act("shell-connections", null, readerReview);
  act("shell-connections", { action: "workspace", section: "apps" }, boardReview);
  receive({ type: "state", value: blocked("reader", 5) });
  act("shell-connections", null, boardReview);
  enter("home", { blockedConnection: null });
  assert.ok(homeSelected(true));
  act("shell-connections", null);
  enter("home", { tasks: [
    { id: "waiting", phase: "waiting", prepared: 0, bytes: 79 },
    ...workspace.tasks, { id: "bad", phase: "conflict" }, { id: "older", phase: "failed" },
  ] });
  assert.ok(contains("0 / 79 bytes") && contains("Name already in use") && !contains("Failed"));
  assert.ok(created("home-save-2") && !created("home-save-3"));
  act("home-save-files", { action: "files" });
  act("home-apps", { action: "workspace", section: "apps" });
  act("home-control", { action: "workspace", section: "control" });
  enter("home", { controlAvailable: true, apps: workspace.apps.map((item, index) =>
    ({ ...item, running: index !== 2, visible: index === 0 })) });
  assert.ok(contains("2 running · 1 in layout") && contains("Available"));
  enter("home");
  act("nav-reader", null); // The Home provider owns this launcher.
  enter("home", { revision: 2, findRequest: true });
  assert.ok(created("workspace-search") && created("find-input") && created("find-reader"));
  assert.ok(!created("apps-manage") && !created("apps-launch-0"));
  act("find-close", null);
  enter("home", { revision: 2, findRequest: true });
  assert.ok(!created("find-input"), "A duplicate command cannot reopen the closed search");
  enter("home", { revision: 3 });
  assert.ok(!created("find-input"), "A normal update must not open Find");
  enter("home", { revision: 4, findRequest: true });
  assert.ok(created("find-input"));
  act("find-close", null);
  act("workspace-find", null);
  assert.ok(created("workspace-search") && created("find-input"));
  assert.ok(created("find-reader") && created("find-files") && created("find-control"));
  assert.ok(!created("find-images"), "Only live app destinations belong in search");
  input("find-input", "launch_installed", 1);
  assert.ok(created("find-empty"));
  act("find-reader", null);
  input("find-input", "  READER ", 2);
  act("find-reader", { action: "reader" });
  act("find-reader", null);
  act("workspace-find", null);
  assert.ok(created("find-apps") && created("find-reader"), "A new search must start empty");
  act("find-close", null);
  act("find-apps", null);
  act("workspace-find", null);
  input("find-input", "ctiv", 1);
  act("find-activity", { action: "workspace", section: "activity" });
  enter("activity", { installed: [] });
  act("workspace-find", null);
  assert.ok(!created("find-installed"));
  input("find-input", "  CALENDAR ", 1);
  assert.ok(created("find-installed") && !created("apps-launch-1"));
  act("find-installed", { action: "workspace", section: "apps" });
  act("find-installed", null);
  enter("apps", { catalogLoading: true, installed: [] });
  assert.ok(created("apps-loading") && created("apps-show-all"));
  enter("apps");
  assert.ok(created("apps-launch-1") && !created("apps-launch-0"));
  act("apps-launch-0", null);
  act("apps-launch-1", { action: "launch_installed", id: b.id });
  input("apps-search", "notes", 1);
  enter("apps");
  act("apps-launch-1", null);
  act("workspace-find", null);
  input("find-input", "CALENDAR", 1);
  act("find-installed", { action: "workspace", section: "apps" });
  act("apps-launch-0", null);
  act("apps-launch-1", { action: "launch_installed", id: b.id });
  act("apps-show-all", null);
  assert.ok(created("apps-launch-0") && !created("apps-show-all"));
  act("workspace-find", null);
  input("find-input", "org.example.notes", 1);
  act("find-installed", { action: "workspace", section: "apps" });
  assert.ok(created("apps-launch-0") && !created("apps-launch-1"));
  enter("apps");
  act("apps-launch-1", null);
  act("apps-launch-0", { action: "launch_installed", id: a.id });
  navigate("apps");
  act("apps-launch-1", null);
  act("apps-launch-0", { action: "launch_installed", id: a.id });
  navigate("home");
  act("workspace-find", null);
  input("find-input", "File.Picker", 1);
  act("find-installed", { action: "workspace", section: "apps" });
  enter("apps");
  assert.ok(created("apps-no-match"));
  const picker = { ...b, version: 2, capabilities: ["file.picker"] };
  const nativePicker = "This app can ask you to select one RSS or Atom file (up to 2 MiB) in the system dialog. "
    + "You choose each time. The app receives the text without the file name or path.";
  const webPicker = "Feed requests for installed apps are unavailable on the web.";
  const web = provider(bundle);
  const webApp = { ...picker, capabilities: ["storage.app", "file.picker"] };
  for (const access of [undefined, { capability: "storage.app", state: "denied" },
    { capability: "file.picker", state: "unsupported" }]) {
    web.update({ selected: "home", workspace: { ...workspace, section: "apps", platform: "web",
      installed: [a, { ...webApp, access }] } });
    web.act("apps-info-1", null);
    assert.ok(web.created("apps-picker-access-1") && web.contains("storage.app, file.picker"));
    assert.ok(web.contains(webPicker) && !web.contains(nativePicker), "Web cannot offer a system feed chooser");
    web.act("apps-info-1", null);
  }
  enter("apps", { installed: [a, picker] });
  assert.ok(created("apps-launch-1") && !created("apps-launch-0"), "capability search preserves catalog positions");
  act("apps-info-1", null);
  assert.ok(created("apps-picker-access-1") && !created("apps-storage-access-1"));
  assert.ok(contains(nativePicker) && !contains(webPicker));
  act("apps-launch-0", null);
  act("apps-launch-1", { action: "launch_installed", id: b.id });
  enter("apps", { installed: [a, { ...picker, version: 3, capabilities: [] }] });
  assert.ok(created("apps-no-match"));
  act("apps-launch-1", null);
  act("apps-show-all", null);
  navigate("home");
  enter("home", { platform: "web", managerAvailable: false, installed: [] });
  act("workspace-find", null);
  input("find-input", "calendar", 1);
  assert.ok(created("find-empty") && !created("find-installed"));
  act("find-installed", null);
  act("find-close", null);
  navigate("apps");
  assert.ok(created("apps-launch-0") && created("apps-launch-1") && contains("Development"));
  assert.ok(contains("Bundled") && contains("Version 7"));
  assert.ok(!created("apps-launch-2") && !created("apps-launch-3"));
  act("home-apps", null);
  act("home-control", null);
  act("apps-launch-2", null);
  act("apps-launch-3", null);
  act("apps-launch-4", null);
  act("apps-manage", { action: "manage_apps" });
  input("apps-search", "CALENDAR CAFE\u0301", 1);
  act("apps-launch-0", null);
  act("apps-info-1", null);
  assert.ok(contains(("f".repeat(16) + " ").repeat(4).trim()));
  assert.ok(contains(("c".repeat(16) + " ").repeat(4).trim()));
  assert.ok(created("apps-details-1") && contains("storage.app"));
  assert.ok(created("apps-storage-access-1"));
  assert.ok(contains("Unless denied, this app can use its private storage on launch, including retained data. "
    + "This does not include Home files."));
  act("apps-launch-1", { action: "launch_installed", id: b.id });
  input("apps-search", "missing", 2);
  assert.ok(contains("No matching apps."));
  enter("apps", { managerAvailable: false, installed: [] });
  assert.ok(created("apps-empty"));
  assert.ok(created("apps-manager-unavailable"));
  assert.ok(contains("Open the Cavetto desktop app to check installed packages."));
  assert.ok(!contains("No additional apps installed."), "An unavailable catalog is not evidence of no installs");
  act("apps-manage", null);
  navigate("activity");
  enter("apps", { catalogLoading: true, installed: [] });
  assert.ok(created("apps-loading") && !created("apps-empty"));
  enter("apps", { catalogLoading: true, installed: [a] });
  assert.ok(!created("apps-launch-0"));
  act("apps-launch-0", null);
  enter("apps", { managerOpen: true, installed: [{ ...a, running: true }] });
  assert.ok(contains("Running in this workspace") && created("apps-manager-open"));
  act("apps-launch-0", null);
  act("apps-manage", null);
  enter("apps", { managerOpen: false, installed: [a] });
  assert.ok(created("apps-launch-0") && created("apps-manage"));
  act("apps-launch-0", { action: "launch_installed", id: a.id });
  enter("apps", { catalogIncomplete: true, installed: [] });
  assert.ok(created("apps-incomplete") && !created("apps-empty"));
  assert.ok(!contains("No additional apps installed."));
  enter("apps", { catalogIncomplete: true, installed: [a] });
  act("apps-launch-0", { action: "launch_installed", id: a.id });
  enter("apps", { catalogIncomplete: false, installed: [] });
  assert.ok(created("apps-empty") && contains("No additional apps installed."));
  // A selected app can move as the manager rescans, even between same-name packages.
  const twin = { ...b, label: a.label, publisher: "e".repeat(64), digest: "a".repeat(64) };
  enter("apps", { installed: [a, twin] });
  input("apps-search", "org.example.calendar", 1);
  act("apps-info-1", null);
  act("apps-focus-1", null);
  assert.ok(created("apps-focus") && contains("Selected · org.example.calendar · v1"));
  act("apps-manage", { action: "manage_apps" });
  enter("apps", { managerOpen: true, installed: [{ ...twin, enabled: false }, a] });
  assert.ok(created("apps-details-0") && contains("Disabled"));
  act("apps-launch-0", null);
  act("apps-launch-1", null);
  enter("apps", { installed: [twin, a] });
  act("apps-launch-0", { action: "launch_installed", id: twin.id });
  const replacement = { ...twin, digest: "b".repeat(64), capabilities: ["file.picker"] };
  enter("apps", { installed: [replacement, a] });
  assert.ok(contains("Package changed") && contains("Review changes"));
  act("apps-launch-0", null);
  act("apps-info-0", null);
  assert.ok(created("apps-picker-access-0") && !created("apps-storage-access-0"));
  act("apps-launch-0", { action: "launch_installed", id: twin.id });
  enter("apps", { installed: [{ ...replacement, publisher: a.publisher }, a] });
  assert.ok(contains("Package changed"));
  act("apps-launch-0", null);
  enter("apps", { catalogIncomplete: true, installed: [a] });
  assert.ok(created("apps-missing") && !created("apps-launch-0"));
  act("apps-launch-0", null);
  enter("apps", { installed: [a, { ...replacement, version: 2 }] });
  assert.ok(contains("Package changed"));
  act("apps-launch-1", null);
  act("apps-back", null);
  assert.ok(created("apps-search"));
  act("apps-launch-0", null);
  act("apps-launch-1", { action: "launch_installed", id: twin.id });
  input("apps-search", "", 2);
  const links = [
    { capability: "collect", caller: "feed-reader", provider: "staging-board", version: 1, allowed: true },
    { capability: "save", caller: "staging-board", provider: "file-manager", version: 1, allowed: false },
  ];
  const grants = (available: boolean, confirming = false, unreadable = false) => {
    enter("apps", { access: { available, unreadable, links: [links[0], { ...links[1], confirming }] } });
  };
  grants(false);
  assert.ok(contains("Not allowed") && contains("Allowed") && created("provider-access-readonly"));
  act("provider-collect-revoke", null);
  act("provider-save-allow", null);
  act("builtin-info-reader", null);
  act("builtin-connections-reader", null);
  assert.ok(contains("Reader connections") && created("provider-access-readonly"));
  act("provider-save-allow", null);
  act("provider-collect-revoke", null);
  grants(true);
  assert.ok(created("provider-collect-revoke") && !created("provider-save-allow"));
  act("provider-save-allow", null);
  act("provider-collect-revoke", { action: "provider_access", change: "revoke", capability: "collect" });
  act("nav-reader", { action: "reader" });
  enter("home");
  grants(true);
  act("builtin-info-files", null);
  act("builtin-connections-files", null);
  assert.ok(contains("Files connections") && created("provider-save-allow") && !created("provider-collect-revoke"));
  act("provider-collect-revoke", null);
  act("provider-save-allow", { action: "provider_access", change: "allow", capability: "save" });
  act("provider-save-confirm", null);
  grants(true, true);
  assert.ok(created("provider-save-confirm"));
  act("connections-back", { action: "dismiss_provider_access" });
  grants(true);
  act("provider-save-confirm", null);
  act("builtin-info-board", null);
  act("builtin-connections-board", null);
  assert.ok(contains("Board connections") && created("provider-save-allow") && created("provider-collect-revoke"));
  enter("apps", { access: { available: false, unreadable: true, links: [] } });
  assert.ok(created("provider-access-error") && created("builtin-info-board"));
  act("provider-save-allow", null);
  act("connections-back", null);
  grants(true);
  act("builtin-info-reader", null);
  assert.ok(created("builtin-details-reader") && contains("Running"));
  assert.ok(contains("collect · Allowed") && !contains("save · Not allowed"));
  act("builtin-info-board", null);
  assert.ok(created("builtin-details-board") && contains("save · Not allowed") && contains("collect · Allowed"));
  act("builtin-info-board", null);
  assert.ok(contains("Details"));
  act("provider-collect-revoke", { action: "provider_access", change: "revoke", capability: "collect" });
  act("provider-save-allow", { action: "provider_access", change: "allow", capability: "save" });
  act("provider-save-confirm", null); // A request alone cannot render the privileged choice.
  grants(true, true);
  assert.ok(created("provider-save-review") && contains("Allow saving"));
  act("provider-save-allow", null);
  act("provider-save-cancel", { action: "dismiss_provider_access" });
  act("provider-save-confirm", { action: "provider_access", change: "confirm", capability: "save" });
  grants(false, false, true);
  assert.ok(created("provider-access-error"));
  act("provider-save-confirm", null);
  act("provider-collect-revoke", null);
  navigate("activity");
  assert.ok(contains("Saved") && contains("1234 bytes") && created("activity-result-empty"));
  const tasks = Array.from({ length: 9 }, (_, n) => ({
    id: "save-" + n, phase: n === 8 ? "conflict" : "saved", bytes: n + 1,
  }));
  // A publication and a release from the previous page can share one host turn.
  for (const id of ["activity-open-files", "activity-next", "activity-filter"]) {
    enter("home");
    enter("activity", { tasks });
    const pressed = target(id);
    const next = id === "activity-filter" ? { section: "activity", tasks: [] } : { section: "settings", tasks };
    receive({ type: "state", value: { selected: "home", skin: bundle === "shell" ? "columns" : "deck",
      workspace: { ...workspace, ...next } } });
    act(id, null, pressed);
    enter("activity", { tasks });
    assert.ok(contains("9 tasks") && contains("1 / 2"), id + " must not change a hidden page");
  }
  // An off-page row can be replaced without changing either page count or
  // the first visible task. A press still belongs to the old history.
  const listed = tasks.map((task, index) => ({ ...task, revision: index + 1 }));
  const tracking = { selected: null, updated: false, error: false };
  for (const id of ["activity-next", "activity-filter", "activity-follow-save-0"]) {
    enter("home");
    enter("activity", { tasks: listed, activityWatch: tracking });
    const pressed = target(id);
    const changed = listed.map((task, index) => index === 8 ? { ...task, id: "replacement" } : task);
    receive({ type: "state", value: { selected: "home", skin: bundle === "shell" ? "columns" : "deck",
      workspace: { ...workspace, section: "activity", tasks: changed, activityWatch: tracking } } });
    act(id, null, pressed);
    enter("home");
    enter("activity", { tasks: changed, activityWatch: tracking });
    assert.ok(contains("9 tasks") && contains("1 / 2"), id + " must retain the new history's page");
  }
  enter("home");
  enter("activity", { tasks, latestSave: { status: "unknown" } });
  assert.ok(contains("Check Files") && contains("9 tasks") && contains("1 / 2"));
  assert.ok(!contains("Save · save-8"));
  act("activity-next", null);
  assert.ok(contains("2 / 2") && contains("Save · save-8") && contains("Name already in use"));
  act("activity-filter", null);
  assert.ok(contains("1 task") && !contains("Save · save-0"));
  act("activity-filter", null);
  assert.ok(contains("2 / 2") && !contains("Save · save-0"), "Return to the previous save page");
  const history = Array.from({ length: 18 }, (_, n) => ({
    id: "item-" + n, phase: n % 2 ? "failed" : "saved",
  }));
  enter("activity", { tasks: history });
  assert.ok(contains("2 / 3") && contains("Save · item-8"));
  const earlierPage = target("activity-prev");
  act("activity-next", null);
  assert.ok(contains("3 / 3") && contains("Save · item-16"));
  const allSaves = target("activity-prev");
  act("activity-prev", null, earlierPage);
  assert.ok(!contains("2 / 3"), "a release from the previous page cannot move the current page");
  act("activity-filter", null);
  assert.ok(contains("1 / 2") && contains("Save · item-1"));
  const showAll = target("activity-filter");
  act("activity-next", null);
  assert.ok(contains("2 / 2") && contains("Save · item-17"));
  act("activity-prev", null, allSaves);
  assert.ok(!contains("1 / 2"), "the other filter cannot change this page");
  act("activity-filter", null);
  assert.ok(contains("3 / 3") && contains("Save · item-16"));
  act("activity-filter", null, showAll);
  assert.ok(!contains("2 / 2"), "a stale release cannot invert the new filter");
  act("activity-filter", null);
  assert.ok(contains("2 / 2") && !contains("Save · item-1"), "Issues keep their own page");
  // Opening Files replaces Activity with the home canvas. The host owns the
  // followed task, while this Shell owns just the filter and the two pages.
  const selection = { selected: "a0000017", updated: false, error: false };
  const watchedRows = history.map((task, index) => ({
    ...task, id: "a" + String(index).padStart(7, "0"), revision: index + 1,
  }));
  const revisited = { tasks: watchedRows, activityWatch: selection };
  const unfollowed = { tasks: watchedRows, activityWatch: { ...selection, selected: null } };
  enter("activity", unfollowed);
  const oldFollow = target("activity-follow-a0000017");
  act("activity-follow-a0000017", { action: "follow_activity_task", id: "a0000017", revision: 18 });
  enter("activity", revisited);
  act("activity-open-files", { action: "files" });
  update({ selected: "files", skin: bundle === "shell" ? "columns" : "deck",
    workspace: { ...workspace, section: "home", tasks: [] } });
  act("nav-activity", { action: "workspace", section: "activity" });
  enter("activity", revisited);
  assert.ok(contains("2 / 2") && contains("Save · a0000017") && contains("Selected · a0000017 · Failed"),
    "returning from Files keeps the issues page and shows the host selection");
  assert.ok(created("activity-follow-a0000017") && !created("activity-follow-a0000001"));
  act("activity-follow-a0000017", null);
  act("activity-filter", null);
  assert.ok(contains("3 / 3") && contains("Save · a0000016"));
  navigate("control");
  act("nav-activity", { action: "workspace", section: "activity" });
  enter("activity", revisited);
  assert.ok(contains("3 / 3") && contains("Save · a0000016"));
  act("activity-filter", null);
  assert.ok(contains("2 / 2") && contains("Show all saves"));
  // The same row can remain mounted on both pages, so check its live
  // listener instead of requiring a redundant text mutation.
  enter("activity", unfollowed);
  act("activity-follow-a0000017", null, oldFollow);
  act("activity-follow-a0000016", null);
  act("activity-follow-a0000017", { action: "follow_activity_task", id: "a0000017", revision: 18 });
  enter("activity", { tasks });
  assert.ok(contains("1 task") && contains("Save · save-8"), "Shrink to the last available page");
  enter("activity", { latestSave: { status: "saved", bytes: 1234 } });
  assert.ok(contains("Saved · 1234 bytes") && created("activity-no-issues"));
  act("activity-filter", null);
  assert.ok(contains("Saved") && contains("1234 bytes"));
  const watched = { id: "a1b2c3d4", phase: "waiting", revision: 2, bytes: 85, prepared: 0 };
  const activityWatch = { selected: null, updated: false, error: false };
  enter("activity", { tasks: [watched] });
  assert.ok(!created("activity-follow-a1b2c3d4"));
  enter("activity", { tasks: [watched], activityWatch });
  const beforeStop = target("activity-follow-a1b2c3d4");
  enter("activity", { tasks: [watched], apps: stopped, activityWatch });
  act("activity-follow-a1b2c3d4", null);
  enter("activity", { tasks: [watched], activityWatch });
  act("activity-follow-a1b2c3d4", null, beforeStop);
  enter("home");
  enter("activity", { tasks: [watched], activityWatch });
  const beforeFilter = target("activity-follow-a1b2c3d4");
  // A filter change and a release on a now hidden task can share one tick.
  dispatch({ publicId: "activity-filter", eventType: "click" });
  act("activity-follow-a1b2c3d4", null, beforeFilter);
  act("activity-filter", null);
  const beforeRevision = target("activity-follow-a1b2c3d4");
  receive({ type: "state", value: { selected: "home", skin: bundle === "shell" ? "columns" : "deck",
    workspace: { ...workspace, section: "activity", tasks: [{ ...watched, revision: 3 }], activityWatch } } });
  act("activity-follow-a1b2c3d4", null, beforeRevision);
  act("activity-follow-a1b2c3d4", { action: "follow_activity_task", id: watched.id, revision: 3 });
  enter("activity", { tasks: [watched], activityWatch });
  act("activity-follow-a1b2c3d4", { action: "follow_activity_task", id: watched.id, revision: 2 });
  enter("activity", { tasks: [watched], activityWatch: { ...activityWatch, selected: watched.id } });
  assert.ok(contains("Following · a1b2c3d4 · Waiting for the library"));
  enter("activity", { tasks: [{ ...watched, phase: "unknown", revision: 132 }],
    activityWatch: { ...activityWatch, selected: watched.id, updated: true } });
  assert.ok(contains("Save updated · a1b2c3d4 · Check Files"));
  act("activity-review-board", null);
  const refreshed = { ...watched, phase: "saved", revision: 1 };
  enter("activity", { tasks: [refreshed], activityWatch: { ...activityWatch, review: refreshed.id } });
  assert.ok(contains("Review update") && !created("activity-watch-selected"));
  const beforeReminderExpires = target("activity-follow-a1b2c3d4");
  act("activity-follow-a1b2c3d4", { action: "follow_activity_task", id: refreshed.id, revision: 1 });
  enter("activity", { tasks: [refreshed], activityWatch });
  assert.ok(contains("Select") && !contains("Review update"));
  act("activity-follow-a1b2c3d4", null, beforeReminderExpires);
  const failed = { ...watched, phase: "failed", revision: 132 };
  const review = { tasks: [failed], latestSave: { status: "failed" },
    activityWatch: { ...activityWatch, selected: failed.id } };
  enter("activity", { ...review, activityWatch: { ...review.activityWatch, error: true } });
  assert.ok(created("activity-watch-error") && contains("Could not update this save. Leave and reopen Activity to check again."));
  act("activity-follow-a1b2c3d4", null);
  act("activity-review-board", null);
  enter("activity", { ...review, activityWatch: { ...activityWatch, error: true } });
  assert.ok(contains("Could not follow this save. Select a task in the current list."));
  // A short task label can collide with another row outside this page.
  enter("home");
  enter("activity", { ...review, tasks: [failed, ...listed.slice(0, 7), { ...failed, revision: 133 }] });
  assert.ok(contains("9 tasks") && !created("activity-watch-selected") && !created("activity-follow-a1b2c3d4"));
  act("activity-review-board", null);
  for (const name of ["board", "files"]) {
    enter("activity", review);
    const oldProvider = target("activity-review-board");
    const apps = workspace.apps.map(app => app.name === name ? { ...app, generation: "next" } : app);
    receive({ type: "state", value: { selected: "home", skin: bundle === "shell" ? "columns" : "deck",
      workspace: { ...workspace, ...review, section: "activity", apps } } });
    act("activity-review-board", null, oldProvider);
    act("activity-review-board", { action: "board" });
  }
  enter("activity", review);
  const departedReview = target("activity-review-board");
  receive({ type: "state", value: { selected: "home", skin: bundle === "shell" ? "columns" : "deck",
    workspace: { ...workspace, ...review, section: "settings" } } });
  act("activity-review-board", null, departedReview);
  enter("activity", review);
  const firstReview = target("activity-review-board");
  enter("activity", { ...review, tasks: [{ ...failed }] });
  act("activity-review-board", { action: "board" }, firstReview);
  // A failure may be withdrawn in the same tick as the release.
  receive({ type: "state", value: { selected: "home", skin: bundle === "shell" ? "columns" : "deck",
    workspace: { ...workspace, ...review, section: "activity", latestSave: { status: "saved" } } } });
  act("activity-review-board", null, firstReview);
  enter("activity", { ...review, tasks: [{ ...failed, revision: 133 }] });
  act("activity-review-board", null, firstReview);
  act("activity-review-board", { action: "board" });
  enter("activity", { ...review, apps: stopped });
  act("activity-review-board", null);
  act("activity-open-files", null);
  for (const change of [
    { tasks: [failed, { ...watched, id: "cafebabe" }] },
    { tasks: [{ ...failed, id: "cafebabe" }, failed] },
    { latestSave: { status: "unknown" } },
    { tasks: [{ ...failed, phase: "unknown" }], latestSave: { status: "unknown" } },
    { apps: [] },
  ]) {
    enter("activity", { ...review, ...change });
    act("activity-review-board", null);
  }
  enter("activity", { ...review, tasks: [{ ...failed, phase: "conflict" }], latestSave: { status: "conflict" } });
  act("activity-review-board", { action: "board" });
  act("apps-launch-0", null); // Removed surface must not keep a live listener.
  act("activity-open-files", { action: "files" });
  navigate("control");
  const controlPage = pageNode("control");
  assert.ok(controlPage);
  assert.ok(contains("Developer control is unavailable."));
  act("control-refresh", { action: "workspace", section: "control" });
  navigate("settings");
  assert.ok(pageNode("settings"));
  assert.notEqual(pageNode("settings"), controlPage, "A new page must not inherit the previous page's scroll offset");
  act("theme-light", { action: "appearance", theme: "light" });
  enter("settings", { theme: "light" });
  assert.equal(pageNode("settings"), undefined, "A live update must keep the current page mounted");
  assert.ok(contains("Light theme"));
  const controls = operations.filter(op => op[0] === "attr" && op[2] === "theme" && op[3] === "light");
  assert.ok(controls.length >= 7, "navigation and settings actions must adopt light focus styling");
  for (const [, node] of controls) {
    const recipe = operations.find(op => op[0] === "attr" && op[1] === node && op[2] === "stateRecipes")?.[3];
    assert.ok(recipe && typeof recipe === "object" && "hover" in recipe && "pressed" in recipe);
    assert.ok(recipe.hover && typeof recipe.hover === "object" && "background" in recipe.hover);
    assert.ok(recipe.pressed && typeof recipe.pressed === "object" && "background" in recipe.pressed);
    assert.notEqual(recipe.hover.background, recipe.pressed.background);
  }
  act("settings-deck", { action: "switch_skin", skin: "deck" });
  act("settings-files", { action: "files" });
  act("settings-history", { action: "workspace", section: "activity" });
  act("settings-open-privacy", null);
  assert.ok(created("settings-view-privacy"));
  act("settings-privacy-apps", { action: "workspace", section: "apps" });
  act("settings-back", null);
  act("settings-privacy-apps", null);
  act("settings-open-runtime", null);
  assert.ok(contains("3 running") && created("settings-view-runtime"));
  act("settings-runtime-control", { action: "workspace", section: "control" });
  act("settings-runtime-files", { action: "files" });
  act("settings-back", null);
  act("settings-open-services", null);
  assert.ok(contains("Developer control is unavailable.") && contains("Package manager available."));
  act("settings-services-apps", { action: "workspace", section: "apps" });
  enter("settings", { controlAvailable: true, managerAvailable: false });
  assert.ok(contains("Developer control is available.") && contains("Package manager unavailable."));
  act("settings-services-apps", null);
  act("settings-services-control", { action: "workspace", section: "control" });
  act("settings-back", null);
  act("settings-open-about", null);
  assert.ok(contains("Cavetto · Linux · JavaScript"));
  enter("settings", { platform: "macos", apps: [{ name: "shell-deck", version: 2, running: true }] });
  assert.ok(contains("Cavetto · macOS · JavaScript") && contains("Shell · Version 2"));
  act("settings-recovery-activity", { action: "workspace", section: "activity" });
  act("settings-recovery-apps", { action: "workspace", section: "apps" });
  navigate("home");
  assert.ok(created("app-surface") && created("aux-surface"));
  act("settings-recovery-apps", null);
  act("theme-dark", null);
  enter("home", { platform: "android" });
  act("nav-control", { action: "workspace", section: "control" });
  assert.deepEqual(warnings, [], bundle);
}

function verifyBrand() {
  const { update, operations, created } = provider("home");
  for (const id of ["reader", "board", "files", "images", "books", "video"]) {
    assert.ok(created("home-mark-" + id));
  }
  const key = operations.find(op => op[0] === "attr" && op[2] === "id" && op[3] === "home-brand")?.[1];
  assert.ok(key);
  for (const variant of ["reverse", "monochrome"] as const) {
    const source = readFileSync("assets/brand/cavetto/logo/cavetto-symbol-" + variant + ".svg", "utf8");
    const reference = Array.from(source.matchAll(/<path d="([^"]+)" fill="(#[0-9A-F]+)"/g));
    assert.equal(reference.length, 2);
    if (variant === "monochrome") update({ theme: "light", primary: true, placements: [] });
    const marks: unknown = operations.find(op => op[0] === "attr" && op[1] === key && op[2] === "paintCommands")?.[3];
    assert.ok(Array.isArray(marks));
    assert.equal(marks.length, reference.length);
    for (const [index, draw] of marks.entries()) {
      assert.ok(draw.kind === "path" && draw.fill === true && draw.color.a === 1);
      const color = [draw.color.r, draw.color.g, draw.color.b].map(c =>
        Math.round(c * 255).toString(16).padStart(2, "0")).join("");
      assert.equal("#" + color.toUpperCase(), reference[index]?.[2]);
      const shape = draw.ops.map((op: Record<string, number | string>) => {
        const coords = (...keys: string[]) => keys.map(k => Math.round(Number(op[k]) * 10)).join(" ");
        switch (op.op) {
          case "move_to": return "M" + coords("x", "y");
          case "line_to": return "L" + coords("x", "y");
          case "cubic_to": return "C" + coords("cp1x", "cp1y", "cp2x", "cp2y", "x", "y");
          case "close": return "Z";
          default: throw new Error("Unexpected brand path command");
        }
      });
      assert.equal(shape.join(" "), reference[index]?.[1]);
    }
  }
}

function verifyHome() {
  const { update, act, warnings, created, target } = provider("home");
  const entry = { id: 6, provider: "News", contract: 1, size: "Wide", hidden: false };
  const placements = [entry, { ...entry, id: 8, provider: "Files", hidden: true }];
  update({ primary: true, placements });
  assert.ok(created("home-open-6") && !created("home-open-8"));
  for (const app of ["reader", "board", "files", "images", "books", "video"]) {
    act("nav-" + app, { action: "open_workspace_app", app });
  }
  act("home-open-6", { action: "open_workspace_app", app: "reader" });
  update({ primary: true, placements, recent: ["board", "images", "unknown"], disabled: ["images"] });
  assert.ok(created("home-recent-board"));
  assert.ok(!created("home-recent-images") && !created("home-recent-unknown"));
  act("home-recent-board", { action: "open_workspace_app", app: "board" });
  act("home-edit", null);
  const firstRemove = target("home-remove");
  act("home-recent-board", null);
  update({ primary: true, placements: [...placements].reverse() });
  act("home-resize", { action: "home_edit", edit: "resize", id: 6 });
  update({ primary: true, placements });
  act("home-remove", { action: "home_edit", edit: "remove", id: 6 }, firstRemove);
  act("home-earlier", null);
  act("home-later", { action: "home_edit", edit: "later", id: 6 });
  act("home-next", null);
  const beforeDone = target("home-remove");
  act("home-edit", null);
  update({ primary: true, placements });
  act("home-edit", null);
  const secondRemove = target("home-remove");
  assert.notEqual(beforeDone, secondRemove);
  update({ primary: true, placements });
  act("home-remove", null, beforeDone);
  act("home-remove", null, firstRemove);
  act("home-hide", { action: "home_edit", edit: "hide", id: 8 });
  update({ primary: true, placements: [entry] });
  act("home-remove", null, secondRemove);
  act("home-remove", null, firstRemove);
  act("home-duplicate", { action: "home_edit", edit: "duplicate", id: 6 });
  act("home-add-files", { action: "home_add", provider: "files" });
  act("home-reset", null);
  act("home-reset-cancel", null);
  act("home-reset", null);
  act("home-reset-confirm", { action: "home_reset" });
  act("home-reset", null);
  update({ primary: true, storageDenied: true, placements: [], status: "Canvas storage access is unavailable." });
  assert.ok(created("home-status"));
  act("home-reset-confirm", null);
  act("home-add-files", null);
  act("home-edit", null);
  act("home-add-files", null);
  act("nav-reader", { action: "open_workspace_app", app: "reader" });
  update({ primary: true, placements });
  act("home-reset-confirm", null);
  act("home-add-files", null);
  act("home-open-6", { action: "open_workspace_app", app: "reader" });
  update({ primary: false, placements });
  act("nav-reader", null);
  act("home-open-6", null);
  assert.deepEqual(warnings, []);
}

function verifyFiles() {
  const { update, act, warnings, created, contains, input, operations } = provider("file-manager");
  const stopNode = () => operations.find(op => op[0] === "attr" && op[2] === "id" && op[3] === "save-stop")?.[1];
  const base = { files: ["Imports/one.txt", "Documents/two.txt"], canImportFiles: true, canOpenHome: true };
  update(base);
  act("files-import", { action: "import_files" });
  act("files-open-home", { action: "open_home_folder" });
  input("file-search", "ONE", 1);
  assert.ok(contains("Imports/one.txt"));
  const sameTitle = ["Imports/笔记-Café.txt", "Imports/笔记-Cafe\u0301.txt"];
  update({ ...base, files: [...sameTitle, ...base.files] });
  input("file-search", " 笔记-CAFÉ ", 2);
  assert.ok(contains(sameTitle.join("\n")), "retain both original paths in provider order");
  assert.ok(contains("Matches · 2"));
  input("file-search", "absent", 3);
  assert.ok(contains("No matches"));
  act("file-clear", null);
  assert.ok(contains([...sameTitle, ...base.files].join("\n")));
  const scoped = ["Imports/one.txt", "ImportsOther/three.txt", "Archive/Imports-four.txt", "Documents/two.txt"];
  update({ ...base, files: scoped });
  input("file-search", "imports", 4);
  assert.ok(contains(scoped.slice(0, 3).join("\n")) && contains("Matches · 3"), "imports matches any path substring");
  act("file-scope-imports", null);
  assert.ok(contains("Imports/one.txt") && contains("Matches · 1"), "Imports/ prefix with slash intersects the query");
  input("file-search", "two", 5);
  assert.ok(contains("No matches"), "empty filtered list is not empty storage");
  act("file-scope-documents", null);
  assert.ok(contains("Documents/two.txt") && contains("Matches · 1"), "Documents scope with the matching query");
  act("file-clear", null);
  assert.ok(contains(scoped.join("\n")), "file-clear resets both scope and query");
  update({ ...base, importPending: true });
  assert.ok(created("files-cancel-import"));
  act("files-import", null);
  act("files-cancel-import", { action: "cancel_import" });
  update({ ...base, picker: "Article" });
  act("files-import", null);
  act("save-documents", { action: "documents" });
  update({ ...base, task: { id: "test", phase: "waiting", totalBytes: 42 }, storage: {} });
  const held = stopNode();
  assert.ok(typeof held === "number");
  act("storage-cleanup-caches", null);
  act("save-stop", { action: "stop", id: "test" });
  // The failed task's terminal frame may be coalesced before a retry reaches Files.
  const task = { id: "retry", totalBytes: 42, preparedBytes: 17, phase: "preparing", revision: 2 };
  update({ ...base, task: { ...task, phase: "waiting", revision: 1, preparedBytes: 0 } });
  const retry = stopNode();
  act("save-stop", null, held);
  assert.ok(typeof retry === "number" && retry !== held);
  update({ ...base, task });
  assert.ok(contains("Preparing file  ·  17 / 42 bytes prepared"));
  act("save-stop", { action: "stop", id: "retry" }, retry);
  update({ ...base, task: { ...task, phase: "verifying", preparedBytes: 42 } });
  assert.ok(contains("Checking saved file  ·  42 / 42 bytes prepared") && !contains("Export complete"));
  act("save-stop", null, retry);
  act("save-stop", null);
  update({ ...base, task: { ...task, phase: "finished" }, receipt: { status: "cancelled" } });
  assert.ok(contains("No file was created."));
  assert.ok(created("file-recovery"));
  act("save-stop", null);
  update({ ...base, receipt: { status: "failed", reason: "Destination unavailable" } });
  assert.ok(contains("The folder is unavailable. On Board, choose Save as… and pick a different folder."));
  update({ ...base, receipt: { status: "failed", reason: "I/O failure" } });
  assert.ok(contains("Check storage space and file access. On Board, choose Save as… to try again."));
  const diagnostic = "raw host diagnostic";
  update({ ...base, task: { ...task, phase: "finished", diagnostic },
    receipt: { status: "failed", reason: diagnostic, debug: diagnostic } });
  assert.ok(!JSON.stringify(operations).includes(diagnostic), "Scene attributes must also omit diagnostics");
  assert.ok(contains("Check your files first. To try again, select the item on Board and choose Save as…"));
  update({ ...base, backend: "OPFS", receipt: { status: "failed", reason: "Save access expired or revoked" } });
  assert.ok(contains("This save request expired or was revoked. On Board, select the article and choose Save as… again."));
  act("save-documents", null);
  act("save-stop", null);
  update({ ...base, backend: "OPFS", picker: "Article" });
  act("save-archive", { action: "archive" });
  update({ ...base, backend: "OPFS", task: { ...task, id: 1 } });
  const webStop = stopNode();
  assert.ok(typeof webStop === "number");
  update({ ...base, backend: "OPFS", task: { ...task, id: 1, revision: 3, preparedBytes: 28 } });
  act("save-stop", null, retry);
  act("save-stop", { action: "stop", id: 1 }, webStop);
  update({ ...base, receipt: { status: "unknown" } });
  assert.ok(contains("Save unconfirmed. Check the destination before retrying."));
  assert.ok(!created("file-recovery") && !contains("Export complete"));
  act("save-documents", null);
  act("save-archive", null);
  update({ ...base, receipt: { status: "saved", bytes: 1 }, storage: {
    system: { total_bytes: 0 }, app_sandboxes: [{ total_bytes: 1024 }],
    cavetto_home: { total_bytes: 193, file_count: 1 },
  } });
  assert.ok(contains("Verified · 1 byte"));
  assert.ok(contains("System · 0 B\nApp storage · 1.0 KiB across 1 app\nCavetto Home · 193 B across 1 file"));
  update({ ...base, storage: {
    system: { total_bytes: 0 }, app_sandboxes: [{ total_bytes: 100 }, { total_bytes: 200 }],
    cavetto_home: { total_bytes: 0, file_count: 0 },
  } });
  assert.ok(contains("System · 0 B\nApp storage · 300 B across 2 apps\nCavetto Home · 0 B across 0 files"));
  update({ ...base, receipt: { status: "saved", bytes: 42, sha256: "b".repeat(64) } });
  assert.ok(contains("Verified · 42 bytes"));
  assert.ok(!created("file-digest"));
  act("file-receipt-toggle", null);
  assert.ok(created("file-digest"));
  const hash = "4".repeat(64);
  const filename = "article-" + hash.slice(0, 16) + ".txt";
  const saved = { status: "saved", bytes: 193, sha256: hash, file: "Documents/" + filename };
  const recovered = { ...saved, status: "recovered", file: "Archive/" + filename };
  const files = [...base.files, saved.file, recovered.file, saved.file + ".bak", saved.file.toUpperCase()];
  update({ files, receipt: saved });
  act("file-scope-imports", null);
  input("file-search", "no match", 6);
  act("file-receipt-toggle", null);
  assert.ok(created("file-receipt-locate"));
  act("file-receipt-locate", null);
  assert.ok(contains(saved.file) && contains("Matches · 1"));
  input("file-search", saved.file.slice(0, -1), 7);
  assert.ok(contains("Matches · 3"), "editing the located path restores normal substring matching");
  const more = saved.file + ".old";
  update({ files: [...files, more], receipt: recovered });
  assert.ok(contains("Matches · 4"), "a receipt change must preserve a manual query");
  act("file-receipt-toggle", null);
  assert.ok(created("file-receipt-locate"), "same digest in another folder needs its own receipt");
  act("file-receipt-locate", null);
  assert.ok(contains(recovered.file));
  update({ files: [saved.file], receipt: recovered });
  assert.ok(contains("This path is no longer listed in Home."));
  act("file-receipt-locate", null);
  update({ files, receipt: { status: "conflict", file: saved.file } });
  assert.ok(contains(files.join("\n")), "a new result retires only the old exact location");
  assert.ok(created("file-recovery") && contains("The existing file was not verified. On Board, choose Save as… to try again."));
  act("file-receipt-toggle", null);
  assert.ok(created("file-receipt-locate") && !created("file-digest"));
  assert.ok(contains("The existing file was not verified. Check its contents before using it."));
  act("file-receipt-locate", null);
  assert.ok(contains(saved.file));
  update({ files, receipt: { status: "unknown" } });
  assert.ok(contains(files.join("\n")), "failure cannot leave an old exact filter active");
  act("file-receipt-toggle", null);
  assert.ok(!created("file-receipt-locate"));
  assert.deepEqual(warnings, []);
}

verifyWorkspace("shell");
verifyWorkspace("shell-deck");
verifyBrand();
verifyHome();
verifyFiles();
verifyReader();
verifyBoard();
verify("shell");
verify("shell-deck");
// OPML is a separate directory; preview and cancellation cannot replace the live RSS source.
{
  const reader = provider("feed-reader");
  const entry = {url:"https://example.com/feed",title:"News",folder:"Birds"};
  const value = {
    articles:[{id:"first",title:"First article",pages:["First passage"]},
      {id:"article",title:"Current article",pages:["Earlier passage","Current passage"]}],
    trackProgress:true,
    feed:{source:"local",revision:7,canOpen:true,pending:false,
      opml:{available:true,catalog:{version:1,entries:[] as typeof entry[]},preview:null}},
  };
  reader.update(value);
  reader.act("article-next",{action:"read_progress",id:"article",page:0});
  reader.act("article-page",{action:"read_progress",id:"article",page:1});
  reader.act("reader-source-menu",null);
  assert.ok(reader.created("reader-open-opml"));
  reader.act("reader-open-opml",{action:"open_opml"});
  reader.update({...value,feed:{...value.feed,opml:{...value.feed.opml,preview:{token:"selected",entries:[entry],skipped:2}}}});
  reader.act("collect",{action:"collect",id:"article"});
  reader.act("article-page-prev",{action:"read_progress",id:"article",page:0});
  reader.act("article-page",{action:"read_progress",id:"article",page:1});
  reader.act("reader-cancel-opml",{action:"cancel_opml"});
  reader.act("reader-confirm-opml",{action:"confirm_opml",token:"selected",catalog:{version:1,entries:[entry]}});
  assert.deepEqual(value.feed.opml.catalog.entries,[]);
  reader.update({...value,feed:{...value.feed,opml:{...value.feed.opml,catalog:{version:1,entries:[entry]},preview:null}}});
  reader.act("article-page-prev",{action:"read_progress",id:"article",page:0});
  reader.act("collect",{action:"collect",id:"article"});
  reader.input("reader-opml-name","Birds.opml",1);
  reader.act("reader-export-opml",{action:"export_opml",name:"Birds.opml"});
  reader.update({...value,feed:{...value.feed,opml:{...value.feed.opml,available:false}}});
  reader.act("reader-open-opml",null);
  assert.deepEqual(reader.warnings,[]);
}
console.log("FOUNDATION_SHELL_NAVIGATION_OK");

// Keep ordinary/session checkpoint isolation in the existing compiled Reader gate.
await import("./run-reader-progress.js");
// L37: keep the Reader source-entry busy contract on the compiled gate.
await import("./run-reader-busy.js");

// Keep a same-title search result active when Source selection fails or is cancelled.
await import("./run-reader-read-save-source.js");

// L51: exercise duplicate and failed OPML imports through the compiled Reader.
await import("./run-reader-opml-history.js");
