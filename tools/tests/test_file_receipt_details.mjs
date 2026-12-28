// Render the isolated Files business component with the production Solid compiler.
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { build } from "esbuild";
import { buildDefines, solidPlugin } from "../app-build.mjs";

const { outputFiles: [bundle] } = await build({
  stdin: {
    contents: [
      'import { createSignal } from "solid-js";',
      'import { FileReceiptDetails } from "./apps/foundation/file-receipt-details.tsx";',
      'import { mount } from "./packages/cavetto-sdk/src/index.ts";',
      'import { createComponent } from "./renderers/solid.ts";',
      'import { getRoot } from "./shared/scene.js";',
      'const [receipt, setReceipt] = createSignal(globalThis.initialReceipt);',
      'Object.assign(globalThis, { scene: getRoot, setReceipt });',
      'mount(() => createComponent(FileReceiptDetails, {',
      '  get receiptKey() { return receipt().key; },',
      '  get receiptValue() { return receipt().value; },',
      '}));',
    ].join("\n"),
    resolveDir: process.cwd(),
  },
  bundle: true, write: false, format: "iife", platform: "browser",
  conditions: ["browser", "module"], plugins: [solidPlugin(true)],
  define: buildDefines(true),
});
const script = new vm.Script(bundle.text);

function readText(node) {
  assert.ok(node);
  return node.type === "text" ? node.data : Array.from(node.children, readText).join("");
}

function render(initialReceipt) {
  const hostCalls = [];
  const ctx = vm.createContext({
    initialReceipt, console, performance, queueMicrotask, setTimeout, clearTimeout,
    __cavettoCapabilityCall(...args) {
      hostCalls.push(args);
      return { status: "denied" };
    },
  });
  script.runInContext(ctx);
  ctx.__cavettoTick();
  function node(id) {
    const queue = [ctx.scene()];
    while (queue.length) {
      const current = queue.pop();
      if (current.attrs?.id === id) return current;
      queue.push(...current.children);
    }
  }
  return {
    hostCalls, node,
    load(receipt) {
      ctx.setReceipt(receipt);
      ctx.__cavettoTick();
    },
    click(id) {
      const accepted = ctx.__cavettoDispatchEvent({ publicId: id, eventType: "click" });
      ctx.__cavettoTick();
      return accepted;
    },
    text: () => readText(ctx.scene()),
  };
}

// These fixtures have the shape of Files' publicReceipt/receiptValue output.
const sha256 = "a".repeat(64);
const document = { status: "saved", file: "Documents/article-aaaaaaaaaaaaaaaa.txt", bytes: 24, sha256 };
const archive = { ...document, status: "recovered", file: "Archive/article-aaaaaaaaaaaaaaaa.txt" };
function entry(id, receipt) {
  const value = JSON.stringify(receipt);
  return { key: JSON.stringify([id, value]), value };
}

test("code and receipt fields follow the same record, including saves with the same digest", () => {
  const first = entry("save-a", document);
  const second = entry("save-b", archive);
  const view = render(first);
  function expectReceipt(receipt, model) {
    assert.equal(readText(view.node("file-receipt-code-content")), receipt.value);
    assert.equal(readText(view.node("file-receipt-detail-status")), "Status · " + model.status);
    assert.equal(readText(view.node("file-receipt-path")), model.file);
    assert.equal(readText(view.node("file-receipt-detail-bytes")), "Bytes · " + model.bytes);
    assert.equal(readText(view.node("file-digest")).replaceAll(" ", ""), model.sha256);
  }

  expectReceipt(first, document);
  const originalPath = view.node("file-receipt-path");
  view.load({ ...first });
  assert.equal(view.node("file-receipt-path"), originalPath, "unchanged receipt preserves its nodes");
  view.load(second);
  expectReceipt(second, archive);
  assert.notEqual(view.node("file-receipt-path"), originalPath, "a different path is a different receipt");
  assert.ok(!view.text().includes(document.file));

  const secondPath = view.node("file-receipt-path");
  const replacement = entry("save-c", archive);
  view.load(replacement);
  expectReceipt(replacement, archive);
  assert.notEqual(view.node("file-receipt-path"), secondPath, "a different record retires even identical fields");
});

test("withdrawing a receipt clears its text before reopening the same record", () => {
  const pending = entry("save-a", undefined);
  const saved = entry("save-a", document);
  const view = render(pending);
  assert.equal(view.node("file-receipt-details"), undefined);
  view.load(saved);
  const path = view.node("file-receipt-path");
  assert.equal(readText(path), document.file);
  view.load(pending);
  assert.equal(view.node("file-receipt-details"), undefined);
  assert.equal(view.text(), "");
  view.load(saved);
  assert.notEqual(view.node("file-receipt-path"), path);
  assert.equal(readText(view.node("file-receipt-path")), document.file);
  assert.equal(readText(view.node("file-receipt-code-content")), saved.value);
  assert.deepEqual(view.hostCalls, []);
});

test("the read-only detail never writes to the clipboard or shows copy success", () => {
  const view = render(entry("save-a", document));
  assert.equal(view.node("file-receipt-code-copy"), undefined);
  assert.equal(view.click("file-receipt-code-copy"), false);
  assert.deepEqual(view.hostCalls, []);
  assert.equal(view.node("file-receipt-code-copy-status"), undefined);
  assert.ok(!view.text().includes("Copied"));

  const redacted = { status: "saved", bytes: 0, sha256 };
  view.load(entry("remote", redacted));
  assert.equal(readText(view.node("file-receipt-code-content")), JSON.stringify(redacted));
  assert.equal(readText(view.node("file-receipt-detail-bytes")), "Bytes · 0");
  assert.equal(view.node("file-receipt-path"), undefined);

  const conflict = { status: "conflict", file: document.file };
  view.load(entry("conflict", conflict));
  assert.equal(readText(view.node("file-receipt-code-content")), JSON.stringify(conflict));
  assert.equal(view.node("file-digest"), undefined);
  assert.equal(view.node("file-receipt-detail-bytes"), undefined);

  for (const value of [
    JSON.stringify({ status: "unknown" }),
    JSON.stringify({ ...document, reason: "private diagnostics" }),
  ]) {
    view.load({ key: "unavailable", value });
    assert.equal(view.node("file-receipt-details"), undefined);
    assert.equal(view.node("file-receipt-code-content"), undefined);
    assert.deepEqual(view.hostCalls, []);
  }
});
