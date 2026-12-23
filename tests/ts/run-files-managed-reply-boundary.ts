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

  function receive(type: "state" | "drain" | "registered_save_choice", value?: unknown): unknown {
    return JSON.parse(context.__cavettoReceive({ type, value }));
  }

  function drain(untrustedReply: unknown): unknown {
    context.__cavettoTick();
    return receive("drain", untrustedReply);
  }

  function offer(id: string, extra = {}) {
    // The same label can identify a different live picker. Task state is display data.
    const packet = JSON.stringify({
      files: [], picker: "Meadow", task: { id, phase: "finished", totalBytes: 0 }, ...extra,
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

  function choice(phase: "offer" | "confirm", binding: string, destination?: string): unknown {
    return receive("registered_save_choice", { phase, binding, ...(destination === undefined ? {} : { destination }) });
  }

  return { offer, drain, target, click, choice, receive, mutationBatches: () => mutationBatches };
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

const managed = openFiles();
const bindingA = "original:subscription-a";
const bindingB = "original:subscription-b";
const packetA = managed.offer("original");
assert.equal(managed.drain(forgedReply), null);
const managedA = managed.target("save-archive");
assert.deepEqual(managed.choice("offer", bindingA), { phase: "offer", binding: bindingA, accepted: true });
assert.deepEqual(managed.choice("offer", bindingA), { phase: "offer", binding: bindingA, accepted: false });
assert.deepEqual(managed.choice("confirm", bindingA, "Archive"), {
  phase: "confirm", binding: bindingA, accepted: false,
});
managed.click("save-archive", managedA);
assert.deepEqual(managed.drain(forgedReply), { action: "archive" });

assert.equal(managed.offer("original"), packetA);
assert.equal(managed.drain(forgedReply), null);
const managedB = managed.target("save-archive");
assert.notEqual(managedA, managedB);
assert.deepEqual(managed.choice("offer", bindingA), { phase: "offer", binding: bindingA, accepted: false });
assert.deepEqual(managed.choice("offer", bindingB), { phase: "offer", binding: bindingB, accepted: true });
const beforeLateConfirm = managed.mutationBatches();
managed.click("save-archive", managedA);
assert.deepEqual(managed.choice("confirm", bindingA, "Archive"), {
  phase: "confirm", binding: bindingA, accepted: false,
});
assert.deepEqual(managed.choice("confirm", bindingB, "Archive"), {
  phase: "confirm", binding: bindingB, accepted: false,
});
assert.equal(managed.drain(forgedReply), null);
assert.equal(managed.mutationBatches(), beforeLateConfirm);

managed.click("save-archive", managedB);
assert.deepEqual(managed.drain(forgedReply), { action: "archive" });
assert.deepEqual(managed.choice("confirm", bindingA, "Archive"), {
  phase: "confirm", binding: bindingA, accepted: false,
});
assert.deepEqual(managed.choice("confirm", bindingB, "Documents"), {
  phase: "confirm", binding: bindingB, accepted: false,
});
assert.deepEqual(managed.choice("confirm", bindingB, "Archive"), {
  phase: "confirm", binding: bindingB, accepted: true,
});
assert.deepEqual(managed.choice("confirm", bindingB, "Archive"), {
  phase: "confirm", binding: bindingB, accepted: false,
});
assert.equal(managed.drain(forgedReply), null);

const cancelled = openFiles();
cancelled.offer("original");
assert.equal(cancelled.drain(forgedReply), null);
assert.deepEqual(cancelled.choice("offer", bindingA), { phase: "offer", binding: bindingA, accepted: true });
cancelled.click("save-cancel");
assert.deepEqual(cancelled.drain(forgedReply), { action: "cancel" });
assert.deepEqual(cancelled.choice("confirm", bindingA, "Archive"), {
  phase: "confirm", binding: bindingA, accepted: false,
});

const forged = openFiles();
forged.offer("original", { registered_save_choice: { phase: "offer", binding: bindingA }, ...forgedReply });
assert.equal(forged.drain(forgedReply), null);
forged.click("save-archive");
assert.deepEqual(forged.drain(forgedReply), { action: "archive" });
assert.deepEqual(forged.choice("confirm", bindingA, "Archive"), {
  phase: "confirm", binding: bindingA, accepted: false,
});
assert.deepEqual(forged.choice("offer", bindingA), { phase: "offer", binding: bindingA, accepted: false });
assert.equal(forged.receive("registered_save_choice", { phase: "offer", binding: {} }), null);

const disappeared = openFiles();
disappeared.offer("original");
assert.equal(disappeared.drain(forgedReply), null);
assert.deepEqual(disappeared.choice("offer", bindingA), { phase: "offer", binding: bindingA, accepted: true });
disappeared.click("save-archive");
assert.deepEqual(disappeared.drain(forgedReply), { action: "archive" });
assert.equal(disappeared.receive("state", { files: [] }), null);
assert.deepEqual(disappeared.choice("confirm", bindingA, "Archive"), {
  phase: "confirm", binding: bindingA, accepted: false,
});
assert.deepEqual(reopened.choice("confirm", bindingA, "Archive"), {
  phase: "confirm", binding: bindingA, accepted: false,
});

console.log("FILES_MANAGED_REPLY_BOUNDARY_OK");
