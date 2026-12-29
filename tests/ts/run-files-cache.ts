// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("file-manager");
const publicId = "storage-cleanup-caches";
const text: string[] = [];
let target: number | undefined;
const scene = vm.createContext({
  console, queueMicrotask, setTimeout, clearTimeout, performance,
  cavettoEmit(batch: string) {
    for (const [op, node, attr, value, content] of JSON.parse(batch)) {
      if (op === "attr" && attr === "id" && value === publicId) target = node;
      if (op === "create" && attr === "text") text.push(content);
      if (op === "text") text.push(attr);
    }
  },
});
vm.runInContext(source, scene, { filename: file });

function update(data: object): number | undefined {
  text.length = 0;
  target = undefined;
  scene.__cavettoReceive({ type: "state", value: { files: [], ...data } });
  scene.__cavettoTick();
  assert.equal(scene.__cavettoReceive({ type: "drain" }), "null");
  return target;
}

function click(targetNodeId: number | undefined, expected: object | null) {
  assert.ok(targetNodeId);
  scene.__cavettoDispatchEvent({ eventType: "click", publicId, targetNodeId });
  scene.__cavettoTick();
  assert.deepEqual(JSON.parse(scene.__cavettoReceive({ type: "drain" })), expected);
}

// Cache shares from run-web-storage.py. Private data survives both cleanups.
function storage(images: number, books: number, system: number) {
  return {
    system: { total_bytes: system, cache_bytes: system },
    app_sandboxes: [
      { total_bytes: 13 + images, cache_bytes: images },
      { total_bytes: 10 + books, cache_bytes: books },
    ],
    cavetto_home: { total_bytes: 21, file_count: 2 },
  };
}

const clean = { action: "cleanup_caches" };
const previous = update({ storage: storage(5, 7, 3) });
const first = update({ storage: storage(5, 7, 3) });
click(previous, null); // Queued press from before leaving Files.
click(first, clean);
click(first, null);
assert.ok(text.includes("Cleanup unconfirmed.\nReopen Files to refresh."));
// A denied request can return the same totals on re-entry.
const retry = update({ storage: storage(5, 7, 3) });
click(first, null);
assert.ok(text.includes("App caches · 12 B\nSystem cache · 3 B"));
assert.ok(text.includes("Clear all caches"));
click(retry, clean);
const partial = update({ storage: storage(0, 7, 3) });
assert.ok(text.includes("App caches · 7 B\nSystem cache · 3 B"));
click(retry, null);
scene.__cavettoReceive({ type: "state", value: { files: [], storageError: "Storage summary unavailable." } });
click(partial, null); // Failure queued before the next paint.
assert.ok(text.includes("Storage summary unavailable."));
const busy = update({ storage: storage(0, 7, 3), task: { id: "save", phase: "preparing", totalBytes: 1 } });
click(busy, null);
const fresh = update({ storage: storage(0, 7, 3) });
click(busy, null);
click(fresh, clean);
update({ storage: storage(0, 0, 0) });
assert.ok(text.includes("App caches · 0 B\nSystem cache · 0 B"));
assert.ok(text.includes("System · 0 B\nApp storage · 23 B across 2 apps\nCavetto Home · 21 B across 2 files"));
// A totals-only host cannot tell us how much is reclaimable.
const native = update({ storage: { system: { total_bytes: 4096 }, app_sandboxes: [{ total_bytes: 128 }] } });
assert.ok(text.includes("Cache sizes unavailable.\nReopen Files to refresh totals."));
click(native, clean);
update({ storage: storage(-1, 7, 1024) });
assert.ok(text.includes("App caches · Size unknown\nSystem cache · 1.0 KiB"));
assert.equal(update({ storage: storage(5, 7, 3), storageError: "Storage details unavailable." }), undefined);
assert.ok(text.includes("Storage details unavailable."));
click(update({ storage: storage(5, 7, 3) }), clean);
console.log("FILES_CACHE_OK");
