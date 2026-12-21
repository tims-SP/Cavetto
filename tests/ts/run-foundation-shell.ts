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
  __cavettoDispatchEvent?: (event: { publicId: string; eventType: "click" | "input"; value?: string; inputEpoch?: number }) => void;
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
  const act = (publicId: string, expected: Record<string, unknown> | null) => {
    operations.length = 0;
    dispatch({ publicId, eventType: "click" });
    tick();
    assert.deepEqual(JSON.parse(receive({ type: "drain" })), expected, publicId);
    assert.equal(JSON.parse(receive({ type: "drain" })), null);
  };
  const created = (id: string) => operations.some(op =>
    op[0] === "attr" && op[2] === "id" && op[3] === id);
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
  return { operations, warnings, update, act, created, input, contains };
}

function verify(shell: "shell" | "shell-deck") {
  const { operations, warnings, update, act } = provider(shell);
  const workspace = operations.find(op => op[0] === "attr" && op[2] === "id" && op[3] === "shell-workspace")?.[1];
  assert.ok(workspace);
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

function verifyWorkspace(bundle: "shell" | "shell-deck") {
  const { update, act, input, warnings, created, contains, operations } = provider(bundle);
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
  enter("home", { blockedConnection: "save" });
  assert.ok(created("shell-connections") && contains("Review saving access"));
  act("shell-connections", { action: "workspace", section: "apps" });
  enter("apps", { blockedConnection: "save" });
  act("shell-connections", null);
  enter("home", { blockedConnection: "collect" });
  assert.ok(created("shell-connections") && contains("Review sharing access"));
  act("shell-connections", { action: "workspace", section: "apps" });
  enter("home", { blockedConnection: null });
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
  act("apps-launch-1", { action: "launch_installed", id: b.id });
  navigate("home");
  act("workspace-find", null);
  input("find-input", "File.Picker", 1);
  act("find-installed", { action: "workspace", section: "apps" });
  enter("apps");
  assert.ok(created("apps-no-match"));
  const picker = { ...b, version: 2, capabilities: ["file.picker"] };
  enter("apps", { installed: [a, picker] });
  assert.ok(created("apps-launch-1") && !created("apps-launch-0"), "capability search preserves catalog positions");
  act("apps-info-1", null);
  assert.ok(created("apps-picker-access-1") && !created("apps-storage-access-1"));
  assert.ok(contains("This app can ask you to select one RSS or Atom file (up to 2 MiB) in the system dialog. "
    + "You choose each time. The app receives the text without the file name or path."));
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
  enter("activity", { tasks, latestSave: { status: "unknown" } });
  assert.ok(contains("Check Files") && contains("9 tasks") && contains("1 / 2"));
  assert.ok(!contains("Save · save-8"));
  act("activity-next", null);
  assert.ok(contains("2 / 2") && contains("Save · save-8") && contains("Name already in use"));
  act("activity-filter", null);
  assert.ok(contains("1 task") && !contains("Save · save-0"));
  enter("activity", { latestSave: { status: "saved", bytes: 1234 } });
  assert.ok(contains("Saved · 1234 bytes") && created("activity-no-issues"));
  act("activity-filter", null);
  assert.ok(contains("Saved") && contains("1234 bytes"));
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
  const { update, act, warnings, created } = provider("home");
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
  act("home-recent-board", null);
  act("home-earlier", null);
  act("home-later", { action: "home_edit", edit: "later", id: 6 });
  act("home-next", null);
  act("home-hide", { action: "home_edit", edit: "hide", id: 8 });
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
  const { update, act, warnings, created, contains, input } = provider("file-manager");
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
  act("storage-cleanup-caches", null);
  act("save-stop", { action: "stop", id: "test" });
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
console.log("FOUNDATION_SHELL_NAVIGATION_OK");
