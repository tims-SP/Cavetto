/** Values stored in the application's private JSON key-value store. */
export type JsonValue = null | boolean | number | string | readonly JsonValue[] | {
  readonly [key: string]: JsonValue;
};

/** The host may decline an operation even when the application has declared it. */
export type StorageResult<T> =
  | { readonly ok: true; readonly value: T }
  | { readonly ok: false; readonly code: "UNSUPPORTED_CAPABILITY" | "INVALID_ARGUMENT" | "DENIED" | "STORAGE_ERROR" };

// SpiderMonkey does not require TextEncoder. Count Unicode scalars without allocating a buffer.
function withinLimit(text: string, bytes: number): boolean {
  if (text.length > bytes || /[\uD800-\uDFFF]/u.test(text)) return false;
  let size = 0;
  for (const char of text) {
    const cp = char.codePointAt(0) ?? 0;
    size += cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
    if (size > bytes) return false;
  }
  return true;
}

function invoke(
  action: "get" | "set",
  data: { readonly key: string; readonly value?: JsonValue },
): StorageResult<unknown> {
  if (typeof data.key !== "string" || !data.key || !withinLimit(data.key, 256)) {
    return { ok: false, code: "INVALID_ARGUMENT" };
  }
  const call: unknown = Reflect.get(globalThis, "__cavettoCapabilityCall");
  if (typeof call !== "function") return { ok: false, code: "UNSUPPORTED_CAPABILITY" };

  let payload: string;
  try {
    payload = JSON.stringify(data, (_key, value: unknown) => {
      if (typeof value === "number" && !Number.isFinite(value)
        || typeof value === "string" && !withinLimit(value, 65536)
        || typeof value === "undefined" || typeof value === "function" || typeof value === "symbol") {
        throw new TypeError("Value cannot be stored as JSON");
      }
      return value;
    });
  } catch {
    return { ok: false, code: "INVALID_ARGUMENT" };
  }

  if (!withinLimit(payload, 65536)) return { ok: false, code: "INVALID_ARGUMENT" };

  let reply: unknown;
  try {
    reply = call("storage.app", action, payload);
  } catch {
    return { ok: false, code: "STORAGE_ERROR" };
  }
  if (reply === null || typeof reply !== "object") return { ok: false, code: "STORAGE_ERROR" };
  if ("status" in reply) {
    if (reply.status === "unsupported") return { ok: false, code: "UNSUPPORTED_CAPABILITY" };
    if (reply.status === "denied") return { ok: false, code: "DENIED" };
    return { ok: false, code: "STORAGE_ERROR" };
  }
  if ("key" in reply && reply.key === data.key) {
    if (action === "get" && "value" in reply) return { ok: true, value: reply.value };
    if (action === "set" && "ok" in reply && reply.ok === true) return { ok: true, value: undefined };
  }
  return { ok: false, code: "STORAGE_ERROR" };
}

/** Private storage scoped to the installed application by the host. */
export const storage = Object.freeze({
  /**
   * Read a JSON value. A missing key returns null. Validate stored data before use.
   * @param key - Non-empty key, up to 256 UTF-8 bytes.
   * @returns The host result or a typed failure.
   */
  get(key: string): StorageResult<unknown> {
    return invoke("get", { key });
  },

  /**
   * Persist a value after activation. The host refuses writes during startup.
   * @param key - Non-empty key, up to 256 UTF-8 bytes.
   * @param value - JSON value. The encoded request must fit within 64 KiB.
   * @returns Success only after the storage provider acknowledges the write.
   */
  set(key: string, value: JsonValue): StorageResult<void> {
    const result = invoke("set", { key, value });
    return result.ok ? { ok: true, value: undefined } : result;
  },
});
