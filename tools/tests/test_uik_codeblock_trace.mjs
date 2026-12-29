import assert from "node:assert/strict";
import test from "node:test";
import { clipboard } from "../../packages/cavetto-sdk/src/clipboard.ts";
import { render } from "./uikit_scene.mjs";

function text(node) {
  return node.type === "text" ? node.data : Array.from(node.children, text).join("");
}

test("CodeBlock highlights matched source and only writes the original text on Copy", t => {
  const source = "  const 字 = \"🌱\";\r\n";
  const keyword = "#89B4FA";
  const highlightedLines = [
    [{ text: "  " }, { text: "const", color: keyword }, { text: " 字 = \"🌱\";" }],
    [],
  ];
  const requests = [];
  globalThis.__cavettoCapabilityCall = (...args) => {
    requests.push(args);
    return { ok: true, bytes: Buffer.byteLength(source) };
  };
  t.after(() => { delete globalThis.__cavettoCapabilityCall; });

  const view = render("CodeBlock", { id: "code", code: source, highlightedLines, onCopy: clipboard.writeText });
  const line = view.node("code-line-1");
  assert.equal(text(line), "  const 字 = \"🌱\";");
  assert.equal(line.children[1].attrs.color, keyword);
  assert.ok(view.node("code-line-2"), "highlighting preserves the trailing blank line");
  assert.equal(view.node("code-copy").attrs.name, "Copy code");
  assert.equal(view.node("code-copy-status"), undefined);
  assert.equal(view.dispatch("code-copy", "pointerdown"), false);
  assert.deepEqual(requests, []);

  assert.equal(view.click("code-copy"), true);
  assert.deepEqual(requests, [["clipboard", "write", source]]);
  assert.equal(view.node("code-copy-status").attrs.name, "Copied");
});

test("CodeBlock keeps source text on mismatched highlights and reports copy denial", t => {
  const source = "<tag> content\n";
  const requests = [];
  globalThis.__cavettoCapabilityCall = (...args) => {
    requests.push(args);
    return { status: "denied", error: "private diagnostics" };
  };
  t.after(() => { delete globalThis.__cavettoCapabilityCall; });

  const view = render("CodeBlock", {
    id: "code", code: source, highlightedLines: [[{ text: "<other>" }], []], onCopy: clipboard.writeText,
  });
  assert.equal(text(view.node("code-content")), source);
  assert.equal(view.node("code-line-1"), undefined);
  assert.equal(view.click("code-copy"), true);
  assert.deepEqual(requests, [["clipboard", "write", source]]);
  assert.equal(view.node("code-copy-status").attrs.name, "Copy failed");
  assert.equal(text(view.node("code-copy-status")), "Copy failed");

  const plain = render("CodeBlock", { id: "code", children: source });
  assert.equal(text(plain.node("code-content")), source);
  assert.equal(plain.node("code-copy"), undefined);
  const nonText = render("CodeBlock", { id: "code", code: 123, onCopy: clipboard.writeText });
  assert.equal(nonText.node("code-copy"), undefined);
  assert.equal(requests.length, 1);
});

test("Trace reads structured entries and independently expands and collapses details", () => {
  const view = render("Trace", {
    id: "trace",
    spans: [
      { name: "Open", status: "complete" },
      { id: "render", name: "Render", status: "complete", description: "Scene ready", details: "Scene 42" },
      { id: "capture", name: "Capture", status: "failed", details: "Frame unavailable" },
    ],
  });
  assert.equal(view.node("trace-span-1-toggle"), undefined);
  assert.match(text(view.node("trace-span-1")), /Open.*complete/);
  assert.equal(text(view.node("trace-span-render-description")), "Scene ready");
  const toggle = view.node("trace-span-render-toggle");
  assert.equal(toggle.attrs.name, "Details for Render");
  assert.equal(toggle.attrs.expanded, false);
  assert.equal(view.node("trace-span-render-details"), undefined);

  assert.equal(view.click("trace-span-render-toggle"), true);
  assert.equal(toggle.attrs.expanded, true);
  assert.equal(text(view.node("trace-span-render-details")), "Scene 42");
  assert.equal(view.node("trace-span-capture-details"), undefined);
  assert.equal(view.click("trace-span-capture-toggle"), true);
  assert.equal(text(view.node("trace-span-capture-details")), "Frame unavailable");
  assert.equal(view.click("trace-span-render-toggle"), true);
  assert.equal(view.node("trace-span-render-toggle"), toggle);
  assert.equal(toggle.attrs.expanded, false);
  assert.equal(view.node("trace-span-render-details"), undefined);
  assert.equal(text(view.node("trace-span-capture-details")), "Frame unavailable");
});
