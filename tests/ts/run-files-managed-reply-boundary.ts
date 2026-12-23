// Spec: docs/product/features/FTR-ECO-003-article-save.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("file-manager");

function openFiles() {
  const targets = new Map<string, number>();
  const context = vm.createContext({
    console, queueMicrotask, setTimeout, clearTimeout, performance,
    cavettoEmit(batch: string) {
      for (const [operation, node, attribute, value] of JSON.parse(batch)) {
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
    assert.equal(receive("state", {
      files: [], picker: "Meadow", task: { id, phase: "finished", totalBytes: 0 },
    }), null);
  }

  function target(publicId: string): number {
    const node = targets.get(publicId);
    assert.ok(node, publicId);
    return node;
  }

  function click(publicId: string, targetNodeId = target(publicId)) {
    context.__cavettoDispatchEvent({ eventType: "click", publicId, targetNodeId });
  }

  return { offer, drain, target, click };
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

console.log("FILES_MANAGED_REPLY_BOUNDARY_OK");
