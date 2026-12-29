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
    idle() {
      const prior = mutations;
      assert.equal(drain(), null);
      assert.equal(mutations, prior, role + " idle tick must not change the Scene");
    },
  };
}

test("a pending footer press cannot reverse a newly published workspace layout", async t => {
  const shell = await open(t, "shell");
  const publish = (skin, rail) => shell.publish({ selected: "reader", skin, rail });
  const id = key => shell.node(key).id;
  publish("columns", false);
  const footer = id("shell-footer"), single = id("skin-deck"), sidebar = id("skin-switch");
  publish("columns", true);
  assert.equal(id("skin-deck"), single);
  shell.press("skin-switch", null, sidebar);
  shell.press("skin-switch", { action: "switch_skin" });
  publish("deck", true);
  shell.press("skin-deck", null, single);
  shell.press("skin-deck", { action: "switch_skin", skin: "columns" });
  const split = id("skin-deck");
  publish("columns", false);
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
