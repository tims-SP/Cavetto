// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

for (const bundle of ["shell", "shell-deck"]) {
  const { file, source } = debugBundle(bundle);
  const text: string[] = [];
  const ids = new Map<string, number>();
  const scene = vm.createContext({
    console, queueMicrotask, setTimeout, clearTimeout, performance,
    cavettoEmit(batch: string) {
      for (const [op, node, attr, value, initial] of JSON.parse(batch)) {
        if (op === "attr" && attr === "id") ids.set(value, node);
        if (op === "create" && attr === "text") text.push(initial);
        if (op === "text") text.push(attr);
      }
    },
  });
  vm.runInContext(source, scene, { filename: file });
  function drain(expected: unknown) {
    scene.__cavettoTick();
    const next = () => JSON.parse(scene.__cavettoReceive({ type: "drain" }));
    assert.deepEqual(next(), expected);
    assert.equal(next(), null);
  }
  function click(publicId: string, expected: unknown = null, targetNodeId?: number) {
    scene.__cavettoDispatchEvent({ publicId, eventType: "click", targetNodeId });
    drain(expected);
  }
  const first = Array.from({ length: 32 }, (_, i) => i);
  const second = first.toReversed();
  const save = { capability: "save", caller: "staging-board", provider: "file-manager", version: 1 };
  function publish(choice: number[], generation: string, confirming = false, allowed = false,
    sharing = true, running = true, retryRevoke?: "collect" | "save") {
    text.length = 0;
    ids.clear();
    const apps = [{ name: "board", running: true }, { name: "files", version: 7, generation, running }];
    const links = [
      { capability: "collect", caller: "feed-reader", provider: "staging-board", version: 1, allowed: sharing },
      { ...save, choice: [...choice], confirming, allowed },
    ];
    const workspace = { section: "apps", platform: "linux", theme: "dark", apps, installed: [],
      access: { available: !retryRevoke, unreadable: false, links, retryRevoke } };
    scene.__cavettoReceive({ type: "state", value: {
      selected: "board", skin: bundle === "shell" ? "columns" : "deck", workspace,
    } });
    drain(null);
  }
  const request = (change: unknown) => ({ action: "provider_access", capability: "save", change });
  publish(first, "ab123456");
  click("provider-save-allow", request({ select: first }));
  publish(first, "ab123456", true);
  const oldConfirm = ids.get("provider-save-confirm");
  assert.ok(oldConfirm);
  assert.ok(text.includes("Save v1 · file-manager · Version 7 · Generation ab123456"));

  // Same name and version, but the Host has retired the reviewed offer.
  publish(second, "cd654321");
  click("provider-save-confirm", null, oldConfirm);
  assert.ok(text.includes("Save v1 · file-manager · Version 7 · Generation cd654321"),
    bundle + " must identify the replacement before another review");
  click("provider-save-allow", request({ select: second }));
  publish(second, "cd654321", true);
  click("provider-save-confirm", null, oldConfirm);
  click("provider-save-confirm", request("confirm"));
  publish(second, "cd654321", false, true, false);
  assert.ok(text.includes("Allow Reader to share with Board before saving."));
  click("provider-save-board");
  publish(second, "cd654321", false, true);
  assert.ok(text.includes("Save v1 · file-manager · Version 7 · Generation cd654321"));
  click("provider-save-board", { action: "board" });

  publish(second, "cd654321", false, false, true, false);
  assert.ok(ids.has("provider-save-unavailable"));
  click("provider-save-allow");
  click("provider-save-board");
  for (const capability of ["collect", "save"] as const) {
    const other = capability === "save" ? "collect" : "save";
    publish(second, "cd654321", false, false, false, true, capability);
    const retry = "provider-" + capability + "-revoke";
    const stale = ids.get(retry);
    assert.ok(stale, "only the failed revocation can be retried");
    assert.ok(text.includes("Retry revocation"));
    assert.ok(!ids.has("provider-access-readonly"));
    click("provider-" + other + "-revoke");
    click("provider-" + other + "-allow");
    click("provider-" + capability + "-allow");
    click(retry, { action: "provider_access", capability, change: "revoke" });
    publish(second, "cd654321", false, false, false);
    click(retry, null, stale);
  }
  console.log(bundle, "MOUNTED_FILES_OK");
}
