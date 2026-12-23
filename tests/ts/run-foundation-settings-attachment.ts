// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

// Only the Rune binary is absent in this Node harness. Import the real host
// adapter and its file selection, modal and one-shot dispatch implementation.
const rune = [
  "start", "capture_frame", "validate_batches", "commit_batch", "reset_scene", "snapshot",
  "motion_snapshot", "motion_graph", "motion_trace", "clock_set_mode", "clock_reset",
  "clock_advance", "clock_step_frame", "motion_evaluate", "motion_replay_trajectory", "render_stats",
].map(name => `export const cavetto_web_${name}=null;`).join("");
const hooks = registerHooks({
  resolve(specifier, context, next) {
    if (specifier !== "/pkg/cavetto_rune_web_host.js") return next(specifier, context);
    return { shortCircuit: true, url: "data:text/javascript," + encodeURIComponent("export default null;" + rune) };
  },
});
Object.assign(globalThis, {
  location: { hostname: "example.invalid" },
  window: { location: { search: "" } },
  document: { getElementById: () => null },
});
const { bindRuntimeFileDrop } = await import(pathToFileURL("platforms/web/cavetto-web-runtime.js").href);
hooks.deregister();

class DropElement extends EventTarget {
  children: DropElement[] = [];
  open = false;
  append(...elements: DropElement[]) { this.children.push(...elements); }
  setAttribute() {}
  showModal() { this.open = true; }
  close() { this.open = false; }
  remove() {}
  fire(type: string, fields = {}) {
    const event = Object.assign(new Event(type, { cancelable: true }), fields);
    Object.defineProperty(event, "isTrusted", { value: true });
    this.dispatchEvent(event);
  }
}

type Target = { appId: string; instance: string; generation: number };
type Take = () => { type: "file.drop"; name: string; bytes: number[] } | undefined;

async function host() {
  const body = new DropElement();
  const view = new EventTarget();
  const document = Object.assign(new EventTarget(), {
    defaultView: view, body, visibilityState: "visible", createElement: () => new DropElement(),
  });
  const zone = Object.assign(new DropElement(), { ownerDocument: document });
  let reads = 0;
  let reading: Promise<void> | undefined;
  Object.assign(view, {
    top: view, Node: DropElement, File, performance, setTimeout, clearTimeout,
    FileReader: class {
      static LOADING = 1;
      readyState = 0;
      result?: ArrayBuffer;
      onload?: () => void;
      readAsArrayBuffer(file: File) {
        reads++;
        this.readyState = 1;
        reading = file.arrayBuffer().then(buffer => {
          this.result = buffer;
          this.readyState = 2;
          this.onload?.();
        });
      }
    },
  });
  let scope = new AbortController();
  let generation = 0;
  const queued: Take[] = [];
  let reject = false;
  async function bind() {
    scope.abort();
    scope = new AbortController();
    const target = { appId: "settings", instance: "A", generation: ++generation };
    await bindRuntimeFileDrop({
      zone, scope: { ...target, signal: scope.signal },
      dispatch(actual: Target, take: Take) {
        assert.deepEqual(actual, target);
        queued.push(take);
        if (reject) return Promise.reject(Error("rejected turn"));
      },
    });
  }
  await bind();
  async function select(action: "allow" | "cancel" | "reject", name = "report.json") {
    const file = new File([Uint8Array.of(9, 7)], name);
    const transfer = { dataTransfer: { types: ["Files"], files: [file] } };
    const before = reads;
    reading = undefined;
    reject = action === "reject";
    zone.fire("dragenter", transfer);
    zone.fire("drop", transfer);
    const dialog = body.children.at(-1);
    assert.ok(dialog?.open);
    assert.equal(reads, before);
    const button = dialog.children[action === "cancel" ? 2 : 1];
    assert.ok(button);
    button.fire("click", { button: 0 });
    await reading;
    assert.equal(reads, before + Number(action !== "cancel"));
    const take = queued.shift();
    assert.equal(Boolean(take), action !== "cancel");
    const message = take?.();
    assert.equal(take?.(), undefined);
    return message;
  }
  return { bind, select, dispose: () => scope.abort() };
}

function shell(bundle: string) {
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
    const result = receive(message);
    scene.__cavettoTick();
    if (!expected) assert.equal(operations.length, 0, "rejection must not repaint Settings");
    assert.equal(result, String(expected), bundle);
  }
  navigate("settings");
  return { scene, receive, navigate, drop, operations };
}

for (const bundle of ["shell", "shell-deck"]) {
  test(bundle + " accepts the current approved drop once and preserves pending actions", async t => {
    const adapter = await host();
    t.after(adapter.dispose);
    const { scene, receive, navigate, drop, operations } = shell(bundle);
    assert.equal(await adapter.select("cancel"), undefined);
    assert.equal(await adapter.select("reject"), undefined);
    assert.equal(operations.length, 0);
    const approved = await adapter.select("allow");
    assert.ok(approved);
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
    const misplaced = await adapter.select("allow");
    assert.ok(misplaced);
    drop(misplaced, false);
    navigate("settings");
    drop(approved, false);
    drop(misplaced, false);
    const fresh = await adapter.select("allow");
    assert.ok(fresh);
    drop(fresh, true);
    const stale = await adapter.select("allow");
    assert.ok(stale);
    const replacement = () => "null";
    scene.__cavettoReceive = replacement;
    drop(stale, false);
    assert.equal(scene.__cavettoReceive, replacement);
  });

  for (const change of ["remount", "generation", "newer request"]) {
    test(bundle + " rejects a taken receipt after " + change, async t => {
      const adapter = await host();
      t.after(adapter.dispose);
      const { navigate, drop } = shell(bundle);
      const late = await adapter.select("allow");
      assert.ok(late);
      if (change === "remount") {
        navigate("activity");
        navigate("settings");
      }
      if (change === "generation") await adapter.bind();
      if (change === "newer request") {
        const newer = await adapter.select("allow", "new.json");
        assert.ok(newer);
        drop(newer, true);
      }
      drop(late, false);
      const current = await adapter.select("allow");
      assert.ok(current);
      drop(current, true);
      drop(current, false);
    });
  }
}
