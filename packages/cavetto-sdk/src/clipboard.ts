/** Plain text transfers for a confirmed application with clipboard access. */
export type ClipboardResult<T> =
  | ({ readonly ok: true } & T)
  | { readonly ok: false; readonly code: "DENIED" | "UNSUPPORTED_CAPABILITY" | "INVALID_ARGUMENT" | "UNAVAILABLE" };

function transfer(action: "read"): ClipboardResult<{ readonly text: string }>;
function transfer(action: "write", text: string): ClipboardResult<{ readonly bytes: number }>;
function transfer(action: "read" | "write", text?: string): ClipboardResult<{ text: string } | { bytes: number }> {
  try {
    const call: unknown = Reflect.get(globalThis, "__cavettoCapabilityCall");
    if (typeof call !== "function") return { ok: false, code: "UNSUPPORTED_CAPABILITY" };
    const reply: unknown = action === "read" ? call("clipboard", action) : call("clipboard", action, text);
    if (reply && typeof reply === "object") {
      if ("status" in reply) {
        if (reply.status === "denied") return { ok: false, code: "DENIED" };
        if (reply.status === "unsupported") return { ok: false, code: "UNSUPPORTED_CAPABILITY" };
        if (reply.status === "invalid") return { ok: false, code: "INVALID_ARGUMENT" };
      } else if ("error" in reply || "code" in reply || ("ok" in reply && reply.ok !== true)) {
        // Never return stale text or byte counts from a failed transfer.
        return { ok: false, code: "UNAVAILABLE" };
      } else if (action === "read" && "text" in reply && typeof reply.text === "string") {
        return { ok: true, text: reply.text };
      } else if (action === "write" && "ok" in reply && reply.ok === true && "bytes" in reply
        && typeof reply.bytes === "number" && Number.isSafeInteger(reply.bytes) && reply.bytes >= 0) {
        return { ok: true, bytes: reply.bytes };
      }
    }
  } catch {
    // Clipboard text and host diagnostics must never be echoed on failure.
  }
  return { ok: false, code: "UNAVAILABLE" };
}

/** Use in response to an explicit copy or paste action. */
export const clipboard = Object.freeze({
  /**
   * Read the current system clipboard as plain text.
   * @returns The text with whitespace preserved, or a failure code.
   */
  readText(): ClipboardResult<{ readonly text: string }> {
    return transfer("read");
  },
  /**
   * Replace system clipboard text.
   * @param text - Plain text without U+0000 or unpaired surrogates.
   * @returns The UTF-8 byte count, or a failure code.
   */
  writeText(text: string): ClipboardResult<{ readonly bytes: number }> {
    if (typeof text !== "string" || /[\0\uD800-\uDFFF]/u.test(text)) return { ok: false, code: "INVALID_ARGUMENT" };
    return transfer("write", text);
  },
});
