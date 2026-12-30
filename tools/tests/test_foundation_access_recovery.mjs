// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/product/features/FTR-ECO-003-article-save.md
// Exercise the mounted release apps. The native Workspace tests own grant delivery and idle wakeups.
import assert from "node:assert/strict";
import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";
import { buildApplication } from "../app-build.mjs";

async function open(t, role) {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), "cavetto-access-"));
  t.after(() => fs.rm(dir, { recursive: true, force: true }));
  const entry = path.join(dir, "entry.tsx");
  const output = path.join(dir, "entry.js");
  await fs.writeFile(entry, `
    import ${JSON.stringify(path.resolve("apps/foundation", role + ".tsx"))};
    import { findById, getRoot, getText } from ${JSON.stringify(path.resolve("shared/scene.js"))};
    Object.assign(globalThis, {
      node: id => findById(getRoot(), id),
      text: id => getText(id ? findById(getRoot(), id) : getRoot()),
    });
  `);
  await buildApplication({ entry, output, artifactId: role, framework: "solid", profile: "release" });
  let mutations = 0;
  const app = vm.createContext({
    console, performance, queueMicrotask, setTimeout, clearTimeout,
    cavettoEmit(batch) { mutations += JSON.parse(batch).length; },
  });
  new vm.Script(await fs.readFile(output, "utf8"), { filename: role }).runInContext(app);
  function drain() {
    app.__cavettoTick();
    return JSON.parse(app.__cavettoReceive({ type: "drain" }));
  }
  return {
    node: app.node,
    text: app.text,
    publish(value) {
      app.__cavettoReceive({ type: "state", value: structuredClone(value) });
      assert.equal(drain(), null, role + " must not replay a request on publication");
    },
    press(publicId, expected = null, targetNodeId = app.node(publicId)?.id) {
      assert.ok(targetNodeId, publicId);
      app.__cavettoDispatchEvent({ eventType: "click", publicId, targetNodeId });
      assert.deepEqual(drain(), expected, role + " " + publicId);
    },
    pressTogether(ids, expected) {
      const events = ids.map(publicId => {
        const targetNodeId = app.node(publicId)?.id;
        assert.ok(targetNodeId, publicId);
        return { eventType: "click", phase: "target", publicId, targetNodeId };
      });
      app.__cavettoDispatchEvent(events);
      assert.deepEqual(drain(), expected, ids.join(" + "));
    },
    idle() {
      const prior = mutations;
      assert.equal(drain(), null);
      assert.equal(mutations, prior, role + " idle tick must not change the Scene");
    },
  };
}

test("a pending footer press cannot reverse a newly published workspace layout", async t => {
  const shell = await open(t, "shell");
  const publish = skin => shell.publish({ selected: "reader", skin, rail: skin === "rows" });
  const id = key => shell.node(key).id;
  publish("columns");
  const footer = id("shell-footer"), single = id("skin-deck"), sidebar = id("skin-switch");
  publish("rows");
  assert.equal(id("skin-deck"), single);
  shell.press("skin-switch", null, sidebar);
  shell.press("skin-switch", { action: "switch_skin" });
  publish("deck");
  shell.press("skin-deck", null, single);
  shell.press("skin-deck", { action: "switch_skin", skin: "columns" });
  const split = id("skin-deck");
  publish("columns");
  shell.press("skin-deck", null, split);
  shell.press("skin-deck", { action: "switch_skin", skin: "deck" });
  assert.equal(id("shell-footer"), footer);
  shell.idle();
});

test("Apps waits for the host decision and retires a prior Reader sharing review", async t => {
  const shell = await open(t, "shell");
  function publish(allowed, confirming = false) {
    shell.publish({ selected: "reader", skin: "columns", workspace: {
      section: "apps", platform: "linux", installed: [], apps: [{ name: "reader", running: true }],
      access: { available: true, links: [
        { capability: "collect", caller: "feed-reader", provider: "staging-board", version: 1, allowed, confirming },
        { capability: "save", caller: "staging-board", provider: "file-manager", version: 1, allowed: true },
      ] },
    } });
  }
  const request = change => ({ action: "provider_access", capability: "collect", change });
  publish(true);
  shell.press("builtin-info-reader");
  shell.press("builtin-connections-reader");
  assert.ok(shell.node("connections-back"));
  assert.equal(shell.node("provider-save-revoke"), null);
  const oldRevoke = shell.node("provider-collect-revoke").id;
  shell.press("provider-collect-revoke", request("revoke"));
  publish(false);
  shell.press("provider-collect-allow", request("allow"));
  assert.equal(shell.node("provider-collect-confirm"), null);
  publish(false, true);
  const oldConfirm = shell.node("provider-collect-confirm").id;
  shell.press("provider-collect-cancel", { action: "dismiss_provider_access" });
  publish(false);
  shell.press("provider-collect-allow", request("allow"));
  publish(false, true);
  shell.press("provider-collect-confirm", null, oldConfirm);
  shell.press("provider-collect-confirm", request("confirm"));
  shell.idle();
  assert.equal(shell.text("provider-collect-status"), "Not allowed");
  publish(true);
  assert.equal(shell.text("provider-collect-status"), "Allowed");
  assert.ok(shell.node("connections-back"));
  shell.press("provider-collect-revoke", null, oldRevoke);
  shell.press("provider-collect-revoke", request("revoke"));
});

test("Apps offers saved Web revocation separately from review and failed writes", async t => {
  const shell = await open(t, "shell");
  const publish = (links, policy = {}) => shell.publish({
    selected: "home", skin: "columns", workspace: {
      section: "apps", platform: "web", installed: [], apps: [],
      access: { builtin: true, available: false, unreadable: false, links, ...policy },
    },
  });
  const saved = { version: 1, available: false, allowed: false, confirming: false, revokeSaved: true };
  const save = { ...saved, capability: "save", caller: "staging-board", provider: "file-manager" };
  const books = { ...saved, capability: "books_collect", caller: "books", provider: "staging-board" };
  const edit = { ...saved, capability: "board_edit", caller: "staging-board", provider: "staging-board" };
  const request = capability => ({ action: "provider_access", capability, change: "revoke" });
  publish([save, books, edit]);
  assert.ok(!shell.node("provider-revoke-failed"));
  assert.ok(!shell.node("provider-access-readonly"));
  const old = shell.node("provider-save-revoke").id;
  for (const { capability } of [save, books, edit]) {
    const prefix = "provider-" + capability + "-";
    assert.ok(!shell.node(prefix + "allow"));
    assert.ok(!shell.node(prefix + "confirm"));
    shell.press(prefix + "revoke", request(capability));
  }
  publish([{ ...save, available: true }, books], { available: true });
  shell.press("provider-save-revoke", null, old);
  shell.press("provider-books_collect-revoke", request("books_collect"));
  shell.press("provider-save-allow", { action: "provider_access", capability: "save", change: "allow" });
  publish([{ ...save, revokeSaved: false }]);
  assert.ok(!shell.node("provider-save-revoke"));
  publish([{ ...save, revokeSaved: false }], { retryRevoke: "save" });
  assert.ok(shell.node("provider-revoke-failed"));
  shell.press("provider-save-revoke", request("save"));
});

test("Board storage recovery restores the mounted selection without moving Reader", async t => {
  const reader = await open(t, "feed-reader");
  const board = await open(t, "staging-board");
  const articles = [
    { id: "first", title: "First article", pages: ["Page A"] },
    { id: "second", title: "Second article", pages: ["Page B", "Page C"] },
  ];
  // Both cursors must be off the default row and refer to different articles.
  const items = [...articles].reverse().map(({ id, title }) => ({ id, title, canRead: true }));
  reader.publish({ articles });
  board.publish({ items });
  reader.press("article-next");
  reader.press("article-page");
  board.press("board-next");
  board.press("board-titles");
  assert.equal(board.text("board-selected"), "First article");
  assert.equal(board.text("board-position"), "2 / 2");
  assert.equal(reader.text("article-body"), "Page C");
  const readerRoot = reader.node("reader");
  const boardRoot = board.node("board");
  const collect = reader.node("collect").id;
  const save = board.node("save-as").id;

  reader.publish({ articles, collectBlocked: true, boardStorageDenied: false });
  assert.match(reader.text("collect-blocked"), /sharing is off/);
  // Reopening the connection alone cannot restore Board's private storage.
  reader.publish({ articles, collectBlocked: true, boardStorageDenied: true });
  board.publish({ items: [], unavailable: true, storageDenied: true, saveBlocked: true });
  assert.match(reader.text("collect-blocked"), /storage access is unavailable/);
  assert.equal(reader.text("article-body"), "Page C");
  assert.equal(reader.node("collect").attrs.disabled, true);
  assert.ok(board.node("board-unavailable"));
  assert.doesNotMatch(board.text(), /First article|Second article/);
  for (const id of ["board-title", "board-selected", "board-remove", "save-as", "board-retry"]) {
    assert.equal(board.node(id), null, id);
  }
  reader.press("collect");
  board.press("save-as", null, save);
  reader.idle();
  board.idle();

  board.publish({ items });
  reader.publish({ articles, collectBlocked: false, boardStorageDenied: false });
  assert.equal(reader.node("reader"), readerRoot);
  assert.equal(board.node("board"), boardRoot);
  assert.equal(reader.node("collect-blocked"), null);
  assert.equal(reader.text("article-body"), "Page C");
  assert.equal(board.text("board-selected"), "First article");
  assert.equal(board.text("board-title"), "First article");
  assert.equal(board.text("board-position"), "2 / 2");
  reader.press("collect", null, collect);
  board.press("save-as", null, save);
  reader.press("collect", { action: "collect", id: "second" });
  board.press("save-as", { action: "save_as", id: "first" });
  reader.idle();
  board.idle();
});

test("Home keeps a reset across status and skin updates but drops it after leaving the canvas", async t => {
  const home = await open(t, "home");
  const layout = { primary: true, next_id: 3, visit: "0", placements: [
    { id: 1, provider: "Files", contract: 1, size: "Standard", hidden: false },
    { id: 2, provider: "News", contract: 1, size: "Standard", hidden: false },
  ] };
  home.publish(layout);
  home.press("home-edit");
  home.press("home-next");
  home.press("home-reset");
  const old = home.node("home-reset-confirm").id;
  home.publish({ ...layout, skin: "deck", status: "Ready" });
  assert.equal(home.node("home-reset-confirm").id, old);
  home.publish({ ...layout, visit: "3" });
  assert.equal(home.node("home-reset-confirm")?.id, undefined);
  assert.ok(home.node("home-editor"));
  home.press("home-reset");
  home.press("home-reset-confirm", null, old);
  home.press("home-reset-cancel");
  home.press("home-hide", { action: "home_edit", edit: "hide", id: 2 });
  home.idle();
});

test("Home drains a confirmed reset before later edits or navigation", async t => {
  const home = await open(t, "home");
  const files = { id: 1, provider: "Files", contract: 1, size: "Standard", hidden: false };
  const layout = { primary: true, next_id: 6, placements: [files, { ...files, id: 5 }] };
  home.publish(layout);
  home.press("home-edit");
  home.press("home-next");
  for (const other of ["home-remove", "home-resize", "home-add-files", "nav-books"]) {
    home.press("home-reset");
    home.pressTogether(["home-reset-confirm", other], { action: "home_reset" });
    home.idle();
    home.publish(layout);
  }
  home.press("home-reset");
  home.pressTogether(["home-resize", "home-reset-confirm"], { action: "home_edit", edit: "resize", id: 5 });
  home.press("home-reset");
  home.pressTogether(["home-reset-cancel", "home-reset-confirm"], null);
  home.press("home-reset");
  home.pressTogether(["home-next", "home-reset-confirm"], null);
  home.press("home-resize", { action: "home_edit", edit: "resize", id: 1 });
  home.idle();
});

test("Home keeps editing the selected widget after an unconfirmed layout save", async t => {
  const home = await open(t, "home");
  const files = { id: 1, provider: "Files", contract: 1, size: "Standard", hidden: false };
  const news = { ...files, id: 5, provider: "News" };
  const layout = { primary: true, next_id: 6, visit: "7", placements: [files, news] };
  home.publish(layout);
  home.press("home-edit");
  home.press("home-next");
  home.press("home-reset");
  const old = home.node("home-reset-confirm").id;
  home.press("home-reset-confirm", { action: "home_reset" });
  home.publish({ ...layout, status: "Could not confirm layout save." });
  assert.equal(home.node("home-reset-confirm"), null);
  home.press("home-reset-confirm", null, old);
  home.press("home-resize", { action: "home_edit", edit: "resize", id: 5 });
  home.press("home-reset");
  home.press("home-reset-confirm", { action: "home_reset" });
  home.publish({ ...layout, next_id: 3, placements: [files, { ...news, id: 2 }] });
  home.press("home-resize", { action: "home_edit", edit: "resize", id: 1 });
  home.idle();
});

test("Home restores the canvas and recent apps without reopening an unconfirmed reset", async t => {
  const home = await open(t, "home");
  const layout = { primary: true, next_id: 2, recent: ["books"], placements: [
    { id: 1, provider: "Files", contract: 1, size: "Standard", hidden: false },
  ] };
  home.publish(layout);
  const root = home.node("home");
  assert.ok(home.node("home-recent-books"));
  home.press("home-edit");
  home.press("home-reset");
  const oldConfirm = home.node("home-reset-confirm").id;

  home.publish({ primary: true, next_id: 1, recent: [], placements: [], storageDenied: true,
    status: "Canvas storage access is unavailable." });
  assert.match(home.text("home-status"), /storage access is unavailable/);
  assert.ok(home.node("nav-reader"));
  for (const id of ["home-widget-1", "home-recent-books", "home-edit", "home-reset-confirm"]) {
    assert.equal(home.node(id), null, id);
  }
  home.idle();
  home.publish(layout);
  assert.equal(home.node("home"), root);
  assert.ok(home.node("home-widget-1") && home.node("home-recent-books"));
  assert.equal(home.node("home-editor"), null);
  assert.equal(home.node("home-status"), null);
  home.press("home-edit");
  assert.equal(home.node("home-reset-confirm"), null);
  home.press("home-reset");
  home.press("home-reset-confirm", null, oldConfirm);
  home.press("home-reset-confirm", { action: "home_reset" });
  home.idle();
});
