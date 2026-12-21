// Spec: docs/specs/node-compat.md
// Reject non-JSON data rather than silently dropping properties or converting NaNs.
import {requireFileTransfer} from "./file-transfer.ts";
import {checkTransfer,checkClone} from "./clone-policy";
export function encodeMessage(value: unknown, transfer: readonly unknown[] = []): string {
  const fail = () => Object.assign(new TypeError("Worker messages require JSON-compatible data"), {
    name: "DataCloneError", code: "ERR_WORKER_UNSUPPORTED_DATA",
  });
  checkTransfer(transfer);
  if (transfer.length > 0) throw fail();
  const seen = new Set<object>();
  function visit(item: unknown, depth: number) {
    checkClone(item);
    if (depth > 64) throw fail();
    if (item === null || typeof item === "boolean" || typeof item === "string") return;
    if (typeof item === "number" && Number.isFinite(item)) return;
    if (typeof item !== "object" || seen.has(item)) throw fail();
    requireFileTransfer(item);
    if (!Array.isArray(item) && ![null, Object.prototype].includes(Object.getPrototypeOf(item))) throw fail();
    seen.add(item);
    for (const child of Object.values(item)) visit(child, depth + 1);
  }
  visit(value, 0);
  const text = JSON.stringify(value);
  if (text.length > 65536) throw fail();
  return text;
}
