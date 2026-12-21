import { withinLimit } from "./utf8.ts";

/** A positive ID confirms acceptance by the desktop service. Visibility depends on OS policy. */
export type NotificationResult =
  | { readonly ok: true; readonly id: number }
  | { readonly ok: false; readonly code: "DENIED" | "INVALID_ARGUMENT" | "UNSUPPORTED_CAPABILITY"
    | "RATE_LIMITED" | "UNCONFIRMED" };

/** Plain text notifications for confirmed, signed Linux applications. */
export const notifications = Object.freeze({
  /**
   * Submit one notification after the user grants access in the application manager.
   * @param options - Nonblank title (256 UTF-8 bytes) and optional body (4096 UTF-8 bytes).
   * @returns The service ID or a failure code. Do not automatically retry an unconfirmed send.
   */
  send(options: { readonly title: string; readonly body?: string }): NotificationResult {
    let payload: string;
    try {
      const fields = Reflect.ownKeys(options);
      const { title, body } = options;
      if (!fields.includes("title") || fields.some(key => key !== "title" && key !== "body")
        || typeof title !== "string" || !withinLimit(title, 256) || !title.trim() || title.includes("\0")
        || (fields.includes("body") && (typeof body !== "string" || !withinLimit(body, 4096) || body.includes("\0")))) {
        return { ok: false, code: "INVALID_ARGUMENT" };
      }
      payload = JSON.stringify(fields.includes("body") ? { title, body } : { title });
    } catch {
      return { ok: false, code: "INVALID_ARGUMENT" };
    }

    try {
      const call: unknown = Reflect.get(globalThis, "__cavettoCapabilityCall");
      if (typeof call !== "function") return { ok: false, code: "UNSUPPORTED_CAPABILITY" };
      const reply: unknown = call("notifications", "send", payload);
      if (reply && typeof reply === "object") {
        if ("status" in reply) {
          if (reply.status === "denied") return { ok: false, code: "DENIED" };
          if (reply.status === "unsupported") return { ok: false, code: "UNSUPPORTED_CAPABILITY" };
          if (reply.status === "invalid") return { ok: false, code: "INVALID_ARGUMENT" };
          if (reply.status === "rate_limited") return { ok: false, code: "RATE_LIMITED" };
        } else if ("ok" in reply && reply.ok === true && "id" in reply && typeof reply.id === "number"
          && Number.isInteger(reply.id) && reply.id > 0 && reply.id <= 0xffffffff) {
          return { ok: true, id: reply.id };
        }
      }
    } catch {
      // The service might have accepted the message before the call failed.
    }
    return { ok: false, code: "UNCONFIRMED" };
  },
});
