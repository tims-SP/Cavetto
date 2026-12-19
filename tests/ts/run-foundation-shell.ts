/**
 * Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
 * Check the two compiled Solid shells. GPUI presentation and installation
 * authority are tested separately by the native host.
 */
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import vm from "node:vm";

interface ShellContext {
  __cavettoReceive?: (message: { type: "drain" | "state"; value?: unknown }) => string;
  __cavettoDispatchEvent?: (event: { publicId: string; eventType: "click" }) => void;
  __cavettoTick?: () => void;
}

function verify(shell: "shell" | "shell-deck") {
  const path = `dist/${shell}.debug.js`;
  if (!existsSync(path)) {
    execFileSync(process.execPath, ["tools/build.mjs", "--target=" + shell, "--profile=debug"]);
  }
  const warnings: string[] = [];
  const operations: unknown[][] = [];
  const context: ShellContext & Record<string, unknown> = {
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
  vm.runInNewContext(readFileSync(path, "utf8"), context, { filename: path });
  const { __cavettoReceive: receive, __cavettoDispatchEvent: dispatch, __cavettoTick: tick } = context;
  assert.ok(receive && dispatch && tick, shell);
  const load = (selected: string, extra: Record<string, unknown> = {}) => {
    operations.length = 0;
    receive({ type: "state", value: { rail: false, skin: "columns", selected, ...extra } });
    tick();
  };
  const click = (name: string, expected: Record<string, string>) => {
    dispatch({ publicId: "nav-" + name, eventType: "click" });
    tick();
    assert.deepEqual(JSON.parse(receive({ type: "drain" })), expected);
    assert.equal(JSON.parse(receive({ type: "drain" })), null);
  };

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
  assert.deepEqual(warnings, [], shell + " should not read reactive props outside a tracking scope");
}

verify("shell");
verify("shell-deck");
console.log("FOUNDATION_SHELL_NAVIGATION_OK");
