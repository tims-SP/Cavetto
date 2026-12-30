// Spec: docs/product/features/FTR-ECO-003-article-save.md. Compiled Files controls only.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { isDeepStrictEqual } from "node:util";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

function verify({ file, source }: { file: string; source: string }) {
  const offer = { id: "private-marker-1", label: "Orchid Library" };
  const next = { id: "private-marker-2", label: "Garden Notes" };
  const diagnostic = "https://private-marker-user:private-marker-pass@example.invalid/";
  const targets = new Map<string, number>();
  const batches: string[] = [];
  const unexpectedLog = () => assert.fail("Unexpected Files console output");
  const scene = vm.createContext({
    console: { ...console, log: unexpectedLog, warn: unexpectedLog, error: unexpectedLog },
    queueMicrotask, setTimeout, clearTimeout, performance,
    cavettoEmit(batch: string) {
      assert.ok(!/private-marker|example\.invalid/.test(batch), "Private data in Scene");
      batches.push(batch);
      const ops: unknown = JSON.parse(batch);
      assert.ok(Array.isArray(ops) && ops.every(Array.isArray));
      for (const [op, node, attr, value] of ops) {
        if (op === "attr" && attr === "id") targets.set(value, node);
      }
    },
  });
  vm.runInContext(source, scene, { filename: file });

  const plan = (value: unknown) => JSON.parse(scene.__cavettoReceive({type:"files_webdav", value}));
  assert.deepEqual(JSON.parse(scene.__cavettoReceive({type:"files_webdav_protocol"})), {version:1});
  const version = {sha256:"a".repeat(64), bytes:256 * 1024};
  const common = {version:1, name:"article-aaaaaaaaaaaaaaaa.txt", timeoutMs:30000};
  assert.deepEqual(plan({...version, purpose:"create"}), {...common, method:"PUT", ifNoneMatch:"*",
    contentType:"text/plain;charset=UTF-8", successStatus:201, conflictStatuses:[409,412]});
  for (const purpose of ["readback", "verify"]) {
    assert.deepEqual(plan({...version, purpose}), {...common, method:"GET", successStatus:200});
  }
  for (const request of [null, version, {...version, purpose:"delete"}, ...[
    {bytes:0}, {bytes:1.5}, {bytes:version.bytes + 1}, {sha256:"A".repeat(64)},
    {name:common.name}, {directory:diagnostic}, {ifNoneMatch:""},
  ].map(change => ({...version, purpose:"create", ...change}))]) {
    assert.equal(plan(request), null);
  }

  function flush(expected: Record<string, string> | null = null) {
    scene.__cavettoTick();
    const action = scene.__cavettoReceive({ type: "drain" });
    // Do not print the opaque handle even on assertion failure.
    assert.ok(isDeepStrictEqual(JSON.parse(action), expected), "Unexpected Files action");
    assert.ok(scene.__cavettoReceive({ type: "drain" }) === "null");
  }
  function update(value: object) {
    batches.length = 0;
    scene.__cavettoReceive({ type: "state", value: { files: [], ...value } });
    flush();
  }
  function click(publicId: string, expected: Record<string, string> | null = null,
                 targetNodeId = targets.get(publicId)) {
    batches.length = 0;
    scene.__cavettoDispatchEvent({ publicId, targetNodeId, eventType: "click" });
    flush(expected);
  }
  const contains = (text: string) => batches.some(batch => batch.includes(text));
  const picker = "Meadow";
  const confirm = "save-remote-confirm";
  function select(remoteOffer = offer, title = picker) {
    update({ picker: title, remoteOffer });
    assert.ok(contains(remoteOffer.label) && !contains(confirm), "Expected a choice before confirmation");
    click(confirm);
    click("save-remote");
    assert.ok(contains(confirm) && contains(remoteOffer.label), "Review the destination");
    const held = targets.get(confirm);
    assert.ok(held);
    return held;
  }

  const check = "file-check-remote";
  const unknown = { status: "unknown" };
  const remoteCheck = { id: "private-marker-check", label: "Private collection" };
  const task = { id: "task", totalBytes: 42, phase: "verifying" };
  function eligible() {
    update({ remoteCheck, receipt: unknown, task: { ...task, phase: "finished" } });
    assert.ok(contains("Check remote copy") && !contains(remoteCheck.label));
    const target = targets.get(check);
    assert.ok(target);
    return target;
  }

  // An original receipt can be offered on a fresh launch without an upload in this realm.
  update({ remoteCheck, receipt: unknown });
  assert.ok(contains("Check remote copy") && !contains(remoteCheck.label));
  const previous = targets.get(check);
  assert.ok(previous);
  for (const state of [
    { receipt: unknown, remoteOffer: offer }, { remoteCheck }, { remoteCheck, receipt: { status: "invalid" } },
    ...["saved", "conflict", "recovered", "failed", "cancelled"].map(status => ({ remoteCheck, receipt: { status } })),
    { remoteCheck, receipt: unknown, picker }, { remoteCheck, receipt: unknown, task },
    { remoteCheck, receipt: unknown, importPending: true },
    { receipt: unknown, remoteCheck: { ...remoteCheck, id: " " } },
    { receipt: unknown, remoteCheck: { ...remoteCheck, label: diagnostic } },
  ]) {
    update(state);
    assert.ok(!contains("Check remote copy") && !contains(remoteCheck.label));
    click(check);
  }
  const renewed = eligible();
  assert.notEqual(previous, renewed);
  click(check, null, previous);
  scene.__cavettoReceive({ type: "state", value: { files: [], receipt: unknown } });
  click(check, null, renewed);

  const local = "Documents/article-1234567890abcdef.txt";
  const digest = "1".repeat(64);
  update({ remoteCheck, files: [local], receipt: { status: "recovered", file: local, bytes: 42, sha256: digest } });
  click("file-receipt-toggle");
  assert.ok(contains("file-digest") && !contains("Find in Home") && !contains("file-receipt-path"));
  click("file-receipt-toggle");
  for (const [status, message] of [
    ["recovered", "Original save unconfirmed"], ["conflict", "This file already exists"],
    ["saved", "Verified · 42 bytes"], ["unknown", "Save unconfirmed"],
  ] as const) {
    eligible();
    click(check, { action: "check_remote", id: remoteCheck.id });
    click(check);
    update({ task });
    click(check);
    // The response no longer carries the grant. The Home list has a colliding name.
    const receipt = { status, file: local, bytes: 42, sha256: digest, reason: diagnostic };
    update({ files: [local], receipt });
    assert.ok(contains(message) && !contains("Check remote copy"));
    assert.equal(contains("On Board, choose Save as…"), status === "conflict");
    assert.equal(contains("Verified · 42 bytes"), status === "saved");
    click("file-receipt-toggle");
    assert.equal(contains("file-digest"), status === "saved" || status === "recovered");
    assert.ok(!contains("Find in Home") && !contains("file-receipt-path") && !contains("Open Books"));
    click(check);
  }
  update({ picker });
  click("save-documents", { action: "documents" });
  update({ files: [local], receipt: { status: "recovered", file: local, bytes: 42, sha256: digest } });
  click("file-receipt-toggle");
  assert.ok(contains("Find in Home"), "Local receipts still locate their own file");

  update({ remoteOffer: offer });
  assert.ok(!contains(offer.label));
  for (const remoteOffer of [undefined, null, {}, { ...offer, id: "" }, { ...offer, label: " " },
    { ...offer, label: diagnostic }, { ...offer, label: offer.id }]) {
    update({ picker, remoteOffer, canImportFiles: true, storage: { host_directory_sync_supported: true } });
    assert.ok(contains("WebDAV is unavailable") && !contains("save-remote"));
    click("save-remote");
    click(confirm);
  }
  for (const action of ["documents", "archive", "cancel"]) {
    update({ picker, remoteOffer: offer });
    click("save-" + action, { action });
  }
  select();
  click("save-remote-back");
  click("save-documents", { action: "documents" });
  const cancelled = select();
  click("save-cancel", { action: "cancel" });
  click(confirm, null, cancelled);
  const revoked = select();
  update({ picker });
  click(confirm, null, revoked);

  // State or Back can arrive in the same batch as a queued confirmation.
  const original = select();
  scene.__cavettoReceive({ type: "state", value: { files: [], picker, remoteOffer: next } });
  click(confirm, null, original);
  const review = select();
  scene.__cavettoDispatchEvent({ publicId: "save-remote-back", eventType: "click" });
  click(confirm, null, review);

  select();
  scene.__cavettoDispatchEvent({ publicId: "save-cancel", eventType: "click" });
  click(confirm, { action: "cancel" });

  const held = select();
  const replacement = select();
  assert.notEqual(held, replacement);
  click(confirm, null, held);
  const switched = select(offer, "Another article");
  click(confirm, null, replacement);
  const changed = select(next, "Another article");
  click(confirm, null, switched);
  click("save-remote-back");
  click("save-remote");
  click(confirm, null, changed);
  click(confirm, { action: "save_remote", id: next.id });
  click(confirm);
  click("save-remote");

  update({ receipt: { status: "saved", file: diagnostic, id: next.id, bytes: 42, sha256: "a".repeat(64) } });
  assert.ok(contains("Verified · 42 bytes"));
  click("file-receipt-toggle");
  assert.ok(contains("file-digest") && !contains("file-receipt-locate"));

  for (const [status, message] of [
    ["failed", "Check access in Apps"], ["conflict", "This file already exists"],
    ["unknown", "Save unconfirmed"], ["cancelled", "Save cancelled"],
  ] as const) {
    select();
    click(confirm, { action: "save_remote", id: offer.id });
    update({ receipt: { status, reason: "Save access expired or denied", file: diagnostic, id: offer.id } });
    assert.ok(contains(message) && !contains("Export complete") && !contains("file-receipt-toggle"));
    if (status === "conflict") assert.ok(contains("not verified") && contains("On Board, choose Save as…"));
    click(confirm);
  }
  update({ receipt: { status: "failed", reason: diagnostic } });
  assert.ok(contains("Check your files first"));
  console.log("FILES_REMOTE_SAVE_OK", file);
}

verify(debugBundle("file-manager"));
execFileSync(process.execPath, ["tools/build.mjs", "--target=file-manager", "--profile=release"]);
const file = "dist/file-manager.js";
verify({ file, source: readFileSync(file, "utf8") });
