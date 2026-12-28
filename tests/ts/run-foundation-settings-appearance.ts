// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
// Exercise the compiled Settings controls with host-projected preference results.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";
import type { Theme } from "../../apps/foundation/app.tsx";

interface Controls {
  __cavettoReceive?: (message: { type: "state" | "drain"; value?: unknown }) => string;
  __cavettoDispatchEvent?: (event: { publicId: string; eventType: "click" }) => boolean;
  __cavettoTick?: () => void;
}

for (const shell of ["shell", "shell-deck"]) {
  const ops: unknown[][] = [];
  const warnings: string[] = [];
  const context: Controls & Record<string, unknown> = {
    queueMicrotask, setTimeout, clearTimeout, performance,
    console: { ...console, warn: (...args: unknown[]) => warnings.push(args.join(" ")) },
    cavettoEmit(batch: string) {
      const decoded: unknown = JSON.parse(batch);
      assert.ok(Array.isArray(decoded) && decoded.every(Array.isArray));
      ops.push(...decoded);
    },
  };
  const { file, source } = debugBundle(shell);
  vm.runInNewContext(source, context, { filename: file });
  const { __cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick } = context;
  assert.ok(receive && dispatch && tick);
  let revision = 0;
  const project = (theme: Theme, prefsError = false, files?: { running: boolean; disabled?: boolean }) => {
    ops.length = 0;
    receive({ type: "state", value: {
      selected: "home", skin: shell === "shell" ? "columns" : "deck", rail: false,
      disabled: files?.disabled ? ["files"] : [],
      workspace: { section: "settings", platform: "web", theme, prefsError,
        revision: ++revision, apps: files ? [{ name: "files", running: files.running, visible: false }] : [],
        installed: [], tasks: [], managerAvailable: false },
    } });
    tick();
    assert.equal(receive({ type: "drain" }), "null");
  };
  const choose = (theme: Theme, sends: boolean) => {
    ops.length = 0;
    assert.ok(dispatch({ publicId: "theme-" + theme, eventType: "click" }));
    tick();
    assert.deepEqual(JSON.parse(receive({ type: "drain" })), sends ? { action: "appearance", theme } : null,
      shell + " · " + theme);
    assert.equal(receive({ type: "drain" }), "null");
    assert.ok(!ops.some(op => op[0] === "attr" && op[2] === "theme"), "wait for host acknowledgement");
  };

  project("dark");
  choose("dark", false);
  choose("light", true);
  project("light");
  assert.ok(ops.some(op => op[0] === "text" && op[2] === "Light theme"));
  choose("light", false);
  choose("dark", true);
  project("light", true);
  const alert = ops.find(op => op[0] === "attr" && op[2] === "id" && op[3] === "appearance-error")?.[1];
  assert.equal(typeof alert, "number");
  assert.ok(ops.some(op => op[0] === "attr" && op[1] === alert && op[2] === "role" && op[3] === "alert"));
  choose("dark", true);
  project("dark");
  assert.ok(ops.some(op => op[0] === "text" && op[2] === "Dark theme"));
  project("dark", true);
  choose("dark", true); // Explicit retry after a read error, even on the fallback theme.
  project("dark");
  choose("dark", false);
  // A stopped Files VM can still be listed in the current workspace.
  const openFiles = (enabled: boolean) => {
    const accepted = dispatch({ publicId: "settings-files", eventType: "click" });
    tick();
    assert.deepEqual(JSON.parse(receive({ type: "drain" })), enabled ? { action: "files" } : null, shell);
    assert.equal(accepted, enabled);
    assert.equal(receive({ type: "drain" }), "null");
  };
  project("dark", false, { running: true });
  openFiles(true);
  project("dark", false, { running: false });
  openFiles(false);
  project("dark", false, { running: true, disabled: true });
  openFiles(false);
  project("dark", false, { running: true });
  openFiles(true);
  project("dark");
  openFiles(false);
  assert.deepEqual(warnings, []);
  console.log(shell + " Settings appearance passed");
}
