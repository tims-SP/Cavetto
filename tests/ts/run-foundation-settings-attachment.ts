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
const { createShellFileDrop } = await import(pathToFileURL("platforms/web/cavetto-foundation.js").href);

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
  const lifetime = new AbortController();
  let actor = new AbortController();
  let wakes = 0;
  let reject = false;
  const binding = createShellFileDrop({ zone, signal: lifetime.signal }, () => {
    wakes++;
    if (reject) return Promise.reject(Error("rejected turn"));
  });
  function prepare() {
    return binding.prepare(actor) as Target;
  }
  function replace() {
    actor.abort();
    actor = new AbortController();
  }
  function prompt(name = "report.json") {
    const file = new File([Uint8Array.of(9, 7)], name);
    const transfer = { dataTransfer: { types: ["Files"], files: [file] } };
    const before = reads;
    reading = undefined;

    zone.fire("dragenter", transfer);
    zone.fire("drop", transfer);
    const dialog = body.children.at(-1);
    assert.ok(dialog?.open);
    assert.equal(reads, before);
    const [, allow, cancel] = dialog.children;
    assert.ok(allow && cancel);
    return {
      async allow() { allow.fire("click", { button: 0 }); await reading; },
      cancel() { cancel.fire("click"); },
    };
  }
  const take = () => binding.take(actor) as ReturnType<Take>;
  async function select(action: "allow" | "cancel" | "reject", name = "report.json") {
    const before = reads;
    reject = action === "reject";
    const pending = prompt(name);
    if (action === "cancel") pending.cancel();
    else await pending.allow();
    assert.equal(reads, before + Number(action !== "cancel"));
    const message = take();
    assert.equal(take(), undefined);
    return message;
  }
  async function legacy() {
    const controller = new AbortController();
    let pending: Take | undefined;
    await bindRuntimeFileDrop({
      zone, scope: { appId: "settings", instance: "A", generation: 1, signal: controller.signal },
      dispatch(_target: Target, take: Take) { pending = take; },
    });
    await prompt().allow();
    assert.ok(pending);
    const message = pending();
    controller.abort();
    assert.ok(message);
    return message;
  }
  return {
    prepare, replace, activate: binding.activate, retire: binding.retire, select, prompt, take, legacy,
    counts: () => [reads, wakes], dispose: () => lifetime.abort(),
  };
}

async function shell(bundle: string, adapter: Awaited<ReturnType<typeof host>>) {
  const { file, source } = debugBundle(bundle);
  const operations: unknown[][] = [];
  const scene = vm.createContext({
    console, queueMicrotask, setTimeout, clearTimeout, performance,
    cavettoEmit: (batch: string) => operations.push(...JSON.parse(batch)),
  });
  vm.runInContext(source, scene, { filename: file });
  const receive = scene.__cavettoReceive;
  async function navigate(section: string) {
    if (section !== "settings") adapter.retire();
    const fileDrop = section === "settings" ? adapter.prepare() : undefined;
    receive({ type: "state", value: {
      selected: "home", skin: bundle === "shell" ? "columns" : "deck", rail: false,
      workspace: { section, fileDrop, platform: "web", theme: "dark", apps: [], installed: [], tasks: [] },
    } });
    scene.__cavettoTick();
    if (fileDrop) await adapter.activate();
    operations.length = 0;
  }
  function drop(message: object, expected: boolean) {
    operations.length = 0;
    const result = receive(structuredClone(message));
    scene.__cavettoTick();
    if (!expected) assert.equal(operations.length, 0, "rejection must not repaint Settings");
    assert.equal(result, String(expected), bundle);
  }
  await navigate("settings");
  return { scene, receive, navigate, drop, operations };
}

for (const bundle of ["shell", "shell-deck"]) {
  test(bundle + " accepts the current approved drop once and preserves pending actions", async t => {
    const adapter = await host();
    t.after(adapter.dispose);
    const raw = await adapter.legacy();
    const { scene, receive, navigate, drop, operations } = await shell(bundle, adapter);
    drop(raw, false);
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
    const misplaced = await adapter.select("allow");
    await navigate("activity");
    assert.ok(misplaced);
    drop(misplaced, false);
    await navigate("settings");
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

  test(bundle + " closing A leaves reopened B pending until its own approval", async t => {
    const adapter = await host();
    t.after(adapter.dispose);
    const { navigate, drop, operations } = await shell(bundle, adapter);
    const a = adapter.prompt();
    await navigate("activity");
    await navigate("settings");
    const b = adapter.prompt();
    await a.allow();
    assert.deepEqual(adapter.counts(), [0, 0]);
    assert.equal(adapter.take(), undefined);
    assert.equal(operations.length, 0);
    await b.allow();
    await b.allow();
    assert.deepEqual(adapter.counts(), [1, 1]);
    const result = adapter.take();
    assert.ok(result);
    drop(result, true);
    drop(result, false);
    assert.equal(adapter.take(), undefined);
    const c = adapter.prompt();
    adapter.dispose();
    await c.allow();
    assert.deepEqual(adapter.counts(), [1, 1]);
  });

  test(bundle + " a shell replacement retires an approved, queued take", async t => {
    const adapter = await host();
    t.after(adapter.dispose);
    await shell(bundle, adapter);
    await adapter.prompt().allow();
    assert.deepEqual(adapter.counts(), [1, 1]);
    adapter.replace();
    const next = await shell(bundle === "shell" ? "shell-deck" : "shell", adapter);
    assert.equal(adapter.take(), undefined);
    assert.equal(next.operations.length, 0);
    const fresh = await adapter.select("allow");
    assert.ok(fresh);
    next.drop(fresh, true);
  });

  for (const change of ["remount", "generation", "newer request"]) {
    test(bundle + " rejects a taken receipt after " + change, async t => {
      const adapter = await host();
      t.after(adapter.dispose);
      const { navigate, drop } = await shell(bundle, adapter);
      const late = await adapter.select("allow");
      assert.ok(late);
      if (change === "remount") {
        await navigate("activity");
        await navigate("settings");
      }
      if (change === "generation") {
        adapter.replace();
        await navigate("settings");
      }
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
