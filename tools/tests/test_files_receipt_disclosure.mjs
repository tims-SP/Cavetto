// Follow Files' public receipt through its disclosure with the release compiler.
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { build } from "esbuild";
import { buildDefines, solidPlugin } from "../app-build.mjs";

const { outputFiles: [bundle] } = await build({
  stdin: {
    contents: 'import "./apps/foundation/file-manager.tsx"; import { getRoot } from "./shared/scene.js"; globalThis.scene = getRoot;',
    resolveDir: process.cwd(),
  },
  bundle: true, write: false, format: "iife", platform: "browser",
  conditions: ["browser", "module"], plugins: [solidPlugin(true)], define: buildDefines(true),
});

function mount() {
  const hostCalls = [];
  const ctx = vm.createContext({ console, performance, queueMicrotask, setTimeout, clearTimeout,
    __cavettoCapabilityCall(...args) { hostCalls.push(args); return { status: "denied" }; },
  });
  new vm.Script(bundle.text).runInContext(ctx);
  const find = id => {
    const pending = [ctx.scene()];
    while (pending.length) {
      const node = pending.pop();
      if (node.attrs?.id === id) return node;
      pending.push(...node.children);
    }
  };
  return {
    hostCalls,
    find,
    load(value) { ctx.__cavettoReceive({ type: "state", value }); ctx.__cavettoTick(); },
    appearance(theme) { ctx.__cavettoReceive({ type: "appearance", theme }); ctx.__cavettoTick(); },
    click(id) {
      const handled = ctx.__cavettoDispatchEvent({ publicId: id, eventType: "click" });
      ctx.__cavettoTick();
      return handled;
    },
  };
}

function text(node) {
  assert.ok(node);
  return node.type === "text" ? node.data : Array.from(node.children, text).join("");
}

const path = "Documents/article-aaaaaaaaaaaaaaaa.txt";
const saved = { status: "saved", file: path, bytes: 24, sha256: "a".repeat(64) };
const frame = (id, receipt) => ({files:[path], task:{id, phase:"finished", totalBytes:receipt.bytes ?? 0}, receipt});
const details = "file-receipt-details";
const code = "file-receipt-code-content";
const toggle = "file-receipt-toggle";

function show(view) {
  assert.equal(view.click(toggle), true);
  assert.equal(text(view.find(code)), view.find("file-receipt").attrs.value);
  assert.equal(view.find("file-receipt-code-copy"), undefined);
  assert.equal(view.click("file-receipt-code-copy"), false);
  assert.equal(view.find("file-receipt-code-copy-status"), undefined);
}

test("Files closes a replaced public receipt and clears its old disclosure", () => {
  const view = mount();
  const first = frame(1, saved);
  view.load(first);
  show(view);
  assert.ok(view.find("file-receipt-locate"));
  const original = view.find(details);
  view.load({ ...first });
  assert.ok(view.find(details) === original, "an unchanged receipt keeps its disclosure mounted");
  const changed = frame(1, {...saved, bytes:25});
  view.load(changed);
  assert.equal(view.find(details), undefined);
  view.load(first);
  assert.equal(view.find(details), undefined, "returning to old fields must not resurrect the disclosure");
  show(view);
  assert.ok(view.find(details) !== original, "reopening constructs fresh receipt nodes");
  view.load(frame(2, saved));
  assert.equal(view.find(details), undefined, "a new task may produce identical public fields");
  show(view);
  assert.deepEqual(view.hostCalls, []);
});

test("Files shows only filtered receipt fields and drops details for an unconfirmed save", () => {
  const view = mount();
  view.load(frame(1, {...saved, file:"Private/hidden.txt", reason:"not public"}));
  show(view);
  assert.equal(view.find("file-receipt-path"), undefined);
  assert.equal(view.find("file-receipt-locate"), undefined);
  assert.equal(text(view.find(code)), JSON.stringify({status:"saved",bytes:24,sha256:saved.sha256}));
  view.load(frame(2, {status:"conflict", file:path, bytes:24, sha256:saved.sha256}));
  show(view);
  assert.equal(text(view.find(code)), JSON.stringify({status:"conflict",file:path}));
  assert.equal(view.find("file-digest"), undefined);
  view.load(frame(3, {status:"unknown"}));
  assert.equal(view.find(toggle), undefined);
  assert.equal(view.find(details), undefined);
  assert.deepEqual(view.hostCalls, []);
});

test("open receipt fields follow the Files foreground across theme changes", () => {
  const view = mount();
  const receipts = [saved, { ...saved, status: "recovered" }, { status: "conflict", file: path }];
  for (const [id, receipt] of receipts.entries()) {
    view.load(frame(id + 1, receipt));
    show(view);
    const open = view.find(details);
    const dark = view.find("file-list").attrs.color;
    assert.ok(dark);
    for (const theme of ["dark", "light", "dark"]) {
      view.appearance(theme);
      const ink = view.find("file-list").attrs.color;
      assert.ok(ink);
      assert.equal(ink === dark, theme === "dark");
      assert.equal(view.find(details), open);
      assert.equal(view.find("file-receipt-detail-status").attrs.color, ink);
      assert.equal(view.find("file-receipt-path").attrs.color, ink);
      if (receipt.status === "conflict") {
        assert.equal(view.find("file-receipt-detail-bytes"), undefined);
        assert.equal(view.find("file-digest"), undefined);
      } else {
        const digest = view.find("file-digest");
        const caption = digest.parent.children.find(node => text(node) === "SHA-256");
        assert.equal(caption.attrs.color, ink);
        assert.equal(digest.attrs.color, ink);
        assert.equal(view.find("file-receipt-detail-bytes").attrs.color, ink);
      }
    }
  }
  assert.deepEqual(view.hostCalls, []);
});
