// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

for (const bundle of ["shell", "shell-deck"]) {
  const { file, source } = debugBundle(bundle);
  const operations: unknown[][] = [];
  const scene = vm.createContext({
    console, queueMicrotask, setTimeout, clearTimeout, performance,
    cavettoEmit: (batch: string) => operations.push(...JSON.parse(batch)),
  });
  vm.runInContext(source, scene, { filename: file });
  const receive = scene.__cavettoReceive;
  function navigate(section: string) {
    receive({ type: "state", value: {
      selected: "home", skin: bundle === "shell" ? "columns" : "deck", rail: false,
      workspace: { section, platform: "web", theme: "dark", apps: [], installed: [], tasks: [] },
    } });
    scene.__cavettoTick();
    operations.length = 0;
  }
  function drop(message: object, expected: boolean) {
    operations.length = 0;
    assert.equal(receive(message), String(expected), bundle);
    scene.__cavettoTick();
    if (!expected) assert.deepEqual(operations, [], "rejection must not repaint Settings");
  }

  navigate("settings");
  // The payload shape returned by the Web adapter's authorized take().
  const approved = { type: "file.drop", name: "report.json", bytes: [9, 7] };
  scene.__cavettoDispatchEvent({ publicId: "settings-files", eventType: "click" });
  drop(approved, true);
  assert.ok(operations.some(op => op.includes("Attached: report.json (2 bytes)")), bundle);
  assert.deepEqual(JSON.parse(receive({ type: "drain" })), { action: "files" });
  assert.equal(receive({ type: "drain" }), "null");
  drop(approved, false);
  for (const name of ["", ".", "..", "../x", "a\\b", "a:b", "x\u202ey", "a".repeat(256)]) {
    drop({ ...approved, name }, false);
  }
  for (const bytes of [[], [256], [-1], [0.5], Array(2), Array(65537).fill(0)]) {
    drop({ ...approved, bytes }, false);
  }
  drop({ type: "file.drop", value: approved }, false);
  assert.throws(() => receive({ type: "unknown" }), /Invalid message/);
  navigate("activity");
  const misplaced = { ...approved, name: "wrong.json" };
  drop(misplaced, false);
  navigate("settings");
  drop(approved, false);
  drop(misplaced, false);
  drop({ ...approved }, true);
  const replacement = () => "null";
  scene.__cavettoReceive = replacement;
  drop({ ...approved, name: "stale.json" }, false);
  assert.equal(scene.__cavettoReceive, replacement);
  console.log(bundle, "Settings attachment passed");
}
