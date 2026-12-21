import assert from "node:assert/strict";
import { clipboard } from "../../packages/cavetto-sdk/src/clipboard.ts";

// Synthetic bridge receipts only. Keyboard transfers use run-linux-clipboard.py.
let reply: unknown;
Reflect.set(globalThis, "__cavettoCapabilityCall", () => reply);
try {
  const unavailable = { ok: false, code: "UNAVAILABLE" };
  reply = { code: "UNAVAILABLE", text: "discard" };
  assert.deepEqual(clipboard.readText(), unavailable);
  reply = { ok: false, text: "discard" };
  assert.deepEqual(clipboard.readText(), unavailable);
  reply = { error: "failed", ok: true, bytes: 3, text: "discard" };
  assert.deepEqual(clipboard.readText(), unavailable);
  assert.deepEqual(clipboard.writeText("花"), unavailable);
  reply = { status: "denied", text: "discard" };
  assert.deepEqual(clipboard.readText(), { ok: false, code: "DENIED" });
  reply = { text: " 花\n" };
  assert.deepEqual(clipboard.readText(), { ok: true, text: " 花\n" });
  reply = { ok: true, bytes: 3 };
  assert.deepEqual(clipboard.writeText("花"), { ok: true, bytes: 3 });
} finally {
  Reflect.deleteProperty(globalThis, "__cavettoCapabilityCall");
}
