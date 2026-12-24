// Spec: docs/product/features/FTR-ECO-003-article-save.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

// Capture the numeric targets actually emitted by the compiled provider.
// A lookup by public ID alone always resolves to the newest control.
function open(name: string) {
  const { file, source } = debugBundle(name);
  const ids = new Map<string, number>();
  const scene = vm.createContext({
    console, queueMicrotask, setTimeout, clearTimeout, performance,
    cavettoEmit(batch: string) {
      for (const [op, node, attr, value] of JSON.parse(batch)) {
        if (op === "attr" && attr === "id") ids.set(value, node);
      }
    },
  });
  vm.runInContext(source, scene, { filename: file });
  function drain() {
    scene.__cavettoTick();
    return JSON.parse(scene.__cavettoReceive({ type: "drain" }));
  }
  function target(id: string) {
    const node = ids.get(id);
    assert.ok(node, id);
    return node;
  }
  return {
    target,
    update(value: unknown) {
      scene.__cavettoReceive({ type: "state", value });
      assert.equal(drain(), null);
    },
    click(publicId: string, expected: unknown, targetNodeId = target(publicId)) {
      scene.__cavettoDispatchEvent({ eventType: "click", publicId, targetNodeId });
      assert.deepEqual(drain(), expected, name + " " + publicId);
      assert.equal(drain(), null);
    },
  };
}

const article = { id: "second", title: "Second", pages: ["body"], canRead: true };
const articles = [{ ...article, id: "first", title: "First" }, article];
const reader = open("feed-reader");
reader.update({ articles, collectBlocked: true, boardStorageDenied: true });
const cold = reader.target("collect");
reader.click("collect", null);
reader.update({ articles, collectBlocked: false });
reader.click("collect", null, cold);
reader.click("article-next", null);
for (const boardStorageDenied of [true, false]) {
  const held = reader.target("collect");
  reader.update({ articles, collectBlocked: true, boardStorageDenied });
  reader.click("collect", null);
  reader.update({ articles, collectBlocked: false });
  reader.click("collect", null, held);
  reader.click("collect", { action: "collect", id: article.id });
}

const board = open("staging-board");
board.update({ items: articles });
board.click("board-next", null);
const readAction = { action: "read_collected", id: article.id };
for (const blocked of [
  { items: articles.map(({ id }) => ({ id, title: "Article unavailable", canRead: false })), saveBlocked: true },
  { items: [], storageDenied: true, unavailable: true, saveBlocked: true },
  { items: articles, saveBlocked: true },
]) {
  const save = board.target("save-as");
  const read = board.target("board-read");
  // A save-only revocation leaves the Reader connection untouched.
  const stillReadable = blocked.items.some(item => item.canRead);
  board.update(blocked);
  board.click("save-as", null);
  board.click("board-read", stillReadable ? readAction : null);
  board.update({ items: articles, saveBlocked: false });
  board.click("save-as", null, save);
  board.click("save-as", { action: "save_as", id: article.id });
  board.click("board-read", stillReadable ? readAction : null, read);
  board.click("board-read", readAction);
}
// A per-entry save grant can change independently of the readable reference.
const denied = articles.map(item => ({ ...item, canSave: false }));
const granted = articles.map(item => ({ ...item, canSave: true }));
board.update({ items: denied });
const pendingRead = board.target("board-read");
const deniedSave = board.target("save-as");
board.click("save-as", null);
board.update({ items: granted });
board.click("board-read", readAction, pendingRead);
board.click("save-as", null, deniedSave);
const grantedSave = board.target("save-as");
board.click("save-as", { action: "save_as", id: article.id }, grantedSave);
board.update({ items: denied });
board.click("save-as", null, grantedSave);
board.click("board-read", readAction, pendingRead);
board.click("board-next", null);
board.click("board-read", null, pendingRead);
board.click("board-read", { action: "read_collected", id: "first" });
console.log("SHELL_CONNECTION_RECOVERY_OK");
