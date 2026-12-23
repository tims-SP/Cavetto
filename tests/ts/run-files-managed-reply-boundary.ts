// Spec: docs/product/features/FTR-ECO-003-article-save.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("file-manager");

function openFiles() {
  const targets = new Map<string, number>();
  let mutationBatches = 0;
  const context = vm.createContext({
    console, queueMicrotask, setTimeout, clearTimeout, performance,
    cavettoEmit(batch: string) {
      const operations = JSON.parse(batch);
      if (operations.length) mutationBatches++;
      for (const [operation, node, attribute, value] of operations) {
        if (operation === "attr" && attribute === "id") targets.set(value, node);
      }
    },
  });
  vm.runInContext(source, context, { filename: file });

  function receive(type: "state" | "drain", value?: unknown): unknown {
    return JSON.parse(context.__cavettoReceive({ type, value }));
  }

  function drain(untrustedReply: unknown): unknown {
    context.__cavettoTick();
    return receive("drain", untrustedReply);
  }

  function offer(id: string) {
    // The same label can identify a different live picker. Task state is display data.
    const packet = JSON.stringify({
      files: [], picker: "Meadow", task: { id, phase: "finished", totalBytes: 0 },
    });
    assert.equal(receive("state", JSON.parse(packet)), null);
    return packet;
  }

  function target(publicId: string): number {
    const node = targets.get(publicId);
    assert.ok(node, publicId);
    return node;
  }

  function click(publicId: string, targetNodeId = target(publicId)) {
    context.__cavettoDispatchEvent({ eventType: "click", publicId, targetNodeId });
  }

  return { offer, drain, target, click, mutationBatches: () => mutationBatches };
}

// Exercise only existing state and drain messages. A claimed reply in a drain
// payload supplies no host authority and cannot substitute for a Files choice.
const forgedReply = { accepted: true, taskId: "original", subscription: "claimed", destination: "Archive" };
const files = openFiles();
files.offer("original");
assert.equal(files.drain(forgedReply), null, "no local destination choice");
assert.equal(files.drain(forgedReply), null, "repeated self-reported reply");

const retired = files.target("save-archive");
files.offer("neighbor");
files.click("save-archive", retired); // The old press has not been flushed yet.
assert.equal(files.drain(forgedReply), null, "old press must not choose for an adjacent offer");
assert.notEqual(files.target("save-archive"), retired);
files.click("save-documents");
assert.deepEqual(files.drain(forgedReply), { action: "documents" }, "ordinary Files choice");
files.click("save-archive");
assert.equal(files.drain(forgedReply), null, "the ordinary choice was already drained");

const reopened = openFiles();
reopened.offer("original");
assert.equal(reopened.drain(forgedReply), null, "a fresh VM inherits no choice or reply");
assert.equal(reopened.drain(forgedReply), null, "replaying the old reply still supplies no choice");

// A consumes its ordinary choice before a byte-identical state creates B.
// The stale local node and a claimed reply must leave B untouched.
const sameState = openFiles();
const stateA = sameState.offer("original");
assert.equal(sameState.drain(forgedReply), null);
const archiveA = sameState.target("save-archive");
sameState.click("save-archive", archiveA);
assert.deepEqual(sameState.drain(forgedReply), { action: "archive" });

assert.equal(sameState.offer("original"), stateA, "A and B have byte-identical state");
assert.equal(sameState.drain(forgedReply), null, "B starts without a choice");
const archiveB = sameState.target("save-archive");
assert.notEqual(archiveB, archiveA, "B must have its own control");
const afterReplacement = sameState.mutationBatches();
sameState.click("save-archive", archiveA);
assert.equal(sameState.drain(forgedReply), null, "late A input cannot consume B");
assert.equal(sameState.mutationBatches(), afterReplacement, "late A emits no Scene mutations");

sameState.click("save-archive", archiveB);
assert.deepEqual(sameState.drain(forgedReply), { action: "archive" }, "B needs its own choice");
sameState.click("save-archive", archiveB);
assert.equal(sameState.drain(forgedReply), null, "B emits its choice only once");

console.log("FILES_MANAGED_REPLY_BOUNDARY_OK");
