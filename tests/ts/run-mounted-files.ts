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
    const apps = [
      { name: "board", running: true },
      { name: "files", version: 7, generation, running },
    ];
    const links = [
      { capability: "collect", caller: "feed-reader", provider: "staging-board", version: 1, allowed: sharing },
      { ...save, choice: [...choice], releaseVersion: 7, generation, confirming, allowed },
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
  // A single mounted choice has the same one-decision review as multiple offers.
  scene.__cavettoDispatchEvent({ publicId: "provider-save-cancel", eventType: "click" });
  scene.__cavettoDispatchEvent({ publicId: "provider-save-confirm", eventType: "click" });
  drain({ action: "dismiss_provider_access" });
  publish(second, "cd654321");
  click("provider-save-allow", request({ select: second }));
  publish(second, "cd654321", true);
  click("provider-save-confirm", request("confirm"));
  click("provider-save-confirm", null);
  publish(second, "cd654321", false, true, false);
  assert.ok(text.includes("Allow the source application to share with Board before saving."));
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
  // Exercise the frontend with two offers in the same Host frame. The model
  // uses the existing wire shape. Actual mounted receivers are tested by the Host.
  const a = { ...save, choice: first, confirming: false, allowed: false };
  const b = { ...a, provider: "org.example.archive", choice: second };
  const editor = {
    capability: "board_edit", version: 1, caller: "staging-board", provider: "staging-board",
    allowed: false, confirming: false, available: true, revokeFailed: false,
  };
  type SaveOffer = Omit<typeof a, "choice"> & { choice?: number[]; releaseVersion?: number; generation?: string };
  function receiveOffers(offers: readonly (SaveOffer | typeof editor)[],
    policy: { available?: boolean; unreadable?: boolean; retryRevoke?: "save" } = {},
    files = { name: "files", version: 0, generation: "ab123456", bundled: true, running: true }) {
    text.length = 0;
    ids.clear();
    scene.__cavettoReceive({ type: "state", value: {
      selected: "board", skin: bundle === "shell" ? "columns" : "deck",
      workspace: {
        section: "apps", platform: "linux", theme: "dark", installed: [],
        apps: [{ name: "board", running: true }, files],
        access: { available: true, unreadable: false, links: offers, ...policy },
      },
    } });
  }
  // Editor approval and revocation are available independently of built-in policy.
  const edit = (change: string) => ({ action: "provider_access", capability: "board_edit", change });
  receiveOffers([a, b, editor], { available: false, unreadable: true });
  drain(null);
  assert.ok(!ids.has("provider-save-allow"));
  assert.ok(text.includes("Private Board storage"));
  click("provider-board_edit-allow", edit("allow"));
  receiveOffers([a, b, { ...editor, confirming: true }], { available: false, unreadable: true });
  drain(null);
  click("provider-board_edit-confirm", edit("confirm"));
  receiveOffers([a, b, { ...editor, allowed: true }], { available: false, retryRevoke: "save" });
  drain(null);
  click("provider-board_edit-revoke", edit("revoke"));

  // Failed editor revocation is independent even when Save also needs a retry.
  for (const policy of [{ available: true }, { unreadable: true }, { available: false, retryRevoke: "save" as const }]) {
    receiveOffers([a, b, { ...editor, available: false, revokeFailed: true }], policy);
    drain(null);
    assert.ok(text.includes("Editing paused"));
    assert.ok(text.some(value => value.includes("Restarting may restore editing access.")));
    assert.ok(text.includes("Retry revocation"));
    assert.ok(!ids.has("provider-board_edit-allow"));
    assert.ok(!ids.has("provider-board_edit-confirm"));
    click("provider-board_edit-revoke", edit("revoke"));
  }
  receiveOffers([a, b, editor]);
  drain(null);
  assert.ok(!ids.has("provider-board_edit-revoke"));
  click("provider-board_edit-allow", edit("allow"));

  // Editor review and permission are independent of Save selection and sharing.
  receiveOffers([a, b, { ...editor, confirming: true }]);
  drain(null);
  click("provider-save-choice-1");
  click("provider-save-allow", request({ select: second }));
  receiveOffers([{ ...a, allowed: true }, { ...editor, allowed: true }]);
  drain(null);
  assert.ok(text.includes("Allow the source application to share with Board before saving."));
  assert.ok(!ids.has("provider-save-board"));
  click("provider-save-revoke", request("revoke"));

  receiveOffers([a, b]);
  drain(null);
  assert.ok(text.includes("Choose Files"));
  assert.ok(text.includes("Choose org.example.archive"));
  assert.notEqual(ids.get("provider-save-choice-0"), ids.get("provider-save-choice-1"));
  click("provider-save-allow");
  click("provider-save-choice-1");
  assert.ok(text.includes("Review org.example.archive"));
  const oldReview = ids.get("provider-save-allow");
  assert.ok(oldReview);
  click("provider-save-allow", request({ select: second }));

  // The review belongs to the provider identified in the current Host response.
  receiveOffers([a, { ...b, confirming: true }]);
  drain(null);
  assert.ok(text.includes("Allow org.example.archive to receive the selected article or source excerpt from Board after you choose a save location?"));
  const priorConfirm = ids.get("provider-save-confirm");
  assert.ok(priorConfirm);
  click("provider-save-confirm", request("confirm"));

  const replacement = { ...b, choice: Array.from({ length: 32 }, () => 42) };
  // Replace the offer before ticking to include a still-mounted stale listener.
  receiveOffers([a, replacement]);
  click("provider-save-confirm", null, priorConfirm);
  click("provider-save-allow", null, oldReview);
  click("provider-save-allow", null);
  click("provider-save-choice-1");
  click("provider-save-allow", request({ select: replacement.choice }));

  // Two labels for the same wire identity must not produce a review.
  receiveOffers([{ ...a, choice: replacement.choice }, replacement]);
  drain(null);
  assert.ok(ids.has("provider-save-unavailable"));
  click("provider-save-allow", null);
  receiveOffers([a, { ...b, confirming: true }]);
  drain(null);
  scene.__cavettoDispatchEvent({ publicId: "provider-save-cancel", eventType: "click" });
  scene.__cavettoDispatchEvent({ publicId: "provider-save-confirm", eventType: "click" });
  drain({ action: "dismiss_provider_access" });

  // The same Host identity is initially unapproved and remains reviewable
  // across an unapproved refresh. Revocation retires a previously allowed choice.
  receiveOffers([a, b]);
  drain(null);
  click("provider-save-choice-1");
  receiveOffers([a, { ...b }]);
  drain(null);
  const originalReview = ids.get("provider-save-allow");
  assert.ok(originalReview);
  click("provider-save-allow", request({ select: second }));
  receiveOffers([a, { ...b, confirming: true }]);
  drain(null);
  const originalConfirm = ids.get("provider-save-confirm");
  assert.ok(originalConfirm);
  click("provider-save-confirm", request("confirm"));
  receiveOffers([a, { ...b, allowed: true }]);
  drain(null);
  const originalRevoke = ids.get("provider-save-revoke");
  assert.ok(originalRevoke);
  click("provider-save-revoke", request("revoke"), originalRevoke);

  receiveOffers([a, { ...b }]);
  // A queued second press reaches the previous frame before the next tick.
  // The listener must see the revoked grant and leave the Host queue empty.
  assert.equal(scene.__cavettoDispatchEvent({
    publicId: "provider-save-revoke", targetNodeId: originalRevoke, eventType: "click",
  }), true, bundle + " must exercise the still-mounted Revoke listener");
  drain(null);
  click("provider-save-confirm", null, originalConfirm);
  click("provider-save-allow", null, originalReview);
  assert.ok(!ids.has("provider-save-allow"), bundle + " must require a new selection after same-token revocation");
  click("provider-save-allow");
  click("provider-save-choice-1");
  click("provider-save-allow", request({ select: second }));
  receiveOffers([a, { ...b, confirming: true }]);
  drain(null);
  const regrantConfirm = ids.get("provider-save-confirm");
  assert.ok(regrantConfirm);
  click("provider-save-confirm", request("confirm"));
  receiveOffers([a, { ...b, allowed: true }]);
  drain(null);
  assert.ok(ids.has("provider-save-revoke"));
  click("provider-save-revoke", null, originalRevoke);

  receiveOffers([a, replacement]);
  click("provider-save-confirm", null, regrantConfirm);
  assert.ok(!ids.has("provider-save-allow"), bundle + " must require a new selection after generation change");
  click("provider-save-choice-1");
  click("provider-save-allow", request({ select: replacement.choice }));
  receiveOffers([a, { ...replacement, confirming: true }]);
  drain(null);
  const disappearingConfirm = ids.get("provider-save-confirm");
  assert.ok(disappearingConfirm);
  receiveOffers([a]);
  click("provider-save-confirm", null, disappearingConfirm);
  receiveOffers([a, { ...replacement }]);
  drain(null);
  assert.ok(!ids.has("provider-save-allow"), bundle + " must require a new selection after the provider returns");
  click("provider-save-choice-1");
  click("provider-save-allow", request({ select: replacement.choice }));

  // A signed receiver can still occupy the Files role after its approval
  // is revoked. That role's release metadata cannot identify the next offer.
  const signedA = { ...a, releaseVersion: 1, generation: "a1234567" };
  const signedB = { ...b, releaseVersion: 2, generation: "b709aead" };
  receiveOffers([signedA, signedB]);
  drain(null);
  click("provider-save-choice-1");
  click("provider-save-allow", request({ select: second }));
  receiveOffers([signedA, { ...signedB, confirming: true }]);
  drain(null);
  const bConfirm = ids.get("provider-save-confirm");
  assert.ok(bConfirm);
  const bLabel = text.includes("Save v1 · org.example.archive · Version 2 · Generation b709aead");
  click("provider-save-confirm", request("confirm"));

  const signedBSlot = { name: "files", version: 2, generation: "b709aead", bundled: false, running: true };
  receiveOffers([signedA, { ...signedB, choice: replacement.choice, allowed: true }], {}, signedBSlot);
  drain(null);
  click("provider-save-revoke", request("revoke"));
  const revokedB = { ...signedB, choice: Array.from({ length: 32 }, () => 85) };
  receiveOffers([signedA, revokedB], {}, signedBSlot);
  drain(null);
  click("provider-save-choice-0");
  click("provider-save-allow", request({ select: first }));
  receiveOffers([{ ...signedA, confirming: true }, revokedB], {}, signedBSlot);
  click("provider-save-confirm", null, bConfirm);
  const aLabel = "Save v1 · file-manager";
  assert.ok(text.includes(aLabel + " · Version 1 · Generation a1234567"), bundle + " must label A without B's Files release");
  assert.ok(!text.includes(aLabel + " · Version 2 · Generation b709aead"));
  assert.ok(bLabel, bundle + " must disclose B's own release before confirmation");
  const aConfirm = ids.get("provider-save-confirm");
  assert.ok(aConfirm);

  const nextA = { ...signedA, generation: "a7654321", choice: Array.from({ length: 32 }, () => 86) };
  const nextB = { ...revokedB, generation: "b7654321", choice: Array.from({ length: 32 }, () => 87) };
  receiveOffers([nextA, nextB], {}, signedBSlot);
  click("provider-save-confirm", null, aConfirm);
  assert.ok(!ids.has("provider-save-allow"));
  click("provider-save-choice-0");
  click("provider-save-allow", request({ select: nextA.choice }));
  receiveOffers([{ ...nextA, confirming: true }, nextB], {}, signedBSlot);
  drain(null);
  assert.ok(text.includes(aLabel + " · Version 1 · Generation a7654321"));
  click("provider-save-confirm", request("confirm"));
  receiveOffers([{ ...nextA, allowed: true }, nextB], {}, signedBSlot);
  drain(null);
  click("provider-save-choice-1");
  click("provider-save-allow", request({ select: nextB.choice }));
  receiveOffers([{ ...nextA, allowed: true }, { ...nextB, confirming: true }], {}, signedBSlot);
  drain(null);
  assert.ok(text.includes("Save v1 · org.example.archive · Version 2 · Generation b7654321"));
  click("provider-save-confirm", request("confirm"));

  // Legacy Native and Web offers can both lack release metadata.
  const legacy = { ...save, confirming: false, allowed: false };
  for (const only of [a, legacy]) {
    receiveOffers([only], {}, signedBSlot);
    drain(null);
    assert.ok(text.includes(aLabel));
    assert.ok(!text.some(label => label.startsWith(aLabel + " · ")));
    click("provider-save-allow", request(only === a ? { select: first } : "allow"));
  }

  // Leaving the local Connections review cancels it even when a press on the
  // previous confirmation is already queued. This is not a revocation check.
  receiveOffers([a, b]);
  drain(null);
  click("builtin-info-board", null);
  click("builtin-connections-board", null);
  click("provider-save-choice-1");
  click("provider-save-allow", request({ select: second }));
  receiveOffers([a, { ...b, confirming: true }]);
  drain(null);
  const closingConfirm = ids.get("provider-save-confirm");
  assert.ok(closingConfirm);
  scene.__cavettoDispatchEvent({ publicId: "connections-back", eventType: "click" });
  scene.__cavettoDispatchEvent({
    publicId: "provider-save-confirm", targetNodeId: closingConfirm, eventType: "click",
  });
  drain({ action: "dismiss_provider_access" });
  console.log(bundle, "MOUNTED_FILES_OK");
}
