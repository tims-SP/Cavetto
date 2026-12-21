/** Terminal outcomes of a request that did not deliver a document. */
export type PickTextFailure =
  | "CANCELLED" | "DENIED" | "UNSUPPORTED_CAPABILITY" | "BUSY"
  | "INVALID_ARGUMENT" | "INVALID_FILE" | "INVALID_ENCODING" | "INVALID_CONTENT" | "TOO_LARGE" | "IO_ERROR" | "TIMEOUT";

/** The host returns just the selected text. No persistent grant or path is exposed. */
export type PickTextResult =
  | { readonly ok: true; readonly text: string }
  | { readonly ok: false; readonly code: PickTextFailure };

type Reply = { requestId: number; resolve: (result: PickTextResult) => void };
let pending: Reply | undefined;
const failures = new Set<PickTextFailure>([
  "CANCELLED", "DENIED", "UNSUPPORTED_CAPABILITY", "BUSY", "INVALID_ARGUMENT",
  "INVALID_FILE", "INVALID_ENCODING", "INVALID_CONTENT", "TOO_LARGE", "IO_ERROR", "TIMEOUT",
]);

function failure(code: PickTextFailure): PickTextResult {
  return { ok: false, code };
}

function decode(result: unknown): PickTextResult {
  if (!result || typeof result !== "object" || !("ok" in result)) return failure("IO_ERROR");
  if (result.ok === true && "text" in result && typeof result.text === "string") {
    return { ok: true, text: result.text };
  }
  if (result.ok === false && "code" in result && failures.has(result.code as PickTextFailure)) {
    return failure(result.code as PickTextFailure);
  }
  return failure("IO_ERROR");
}

// The fixed Host message entry runs in a later turn on the same instance.
// IDs correlate delivery. Only the Host decides whether to ask the OS.
function receive(message: unknown): boolean {
  if (!pending || !message || typeof message !== "object"
    || !("type" in message) || message.type !== "file.picker"
    || !("requestId" in message) || message.requestId !== pending.requestId) return false;
  const { resolve } = pending;
  pending = undefined;
  try {
    resolve(decode("result" in message ? message.result : undefined));
  } catch {
    // A malformed reply must not leave this request unresolved forever.
    resolve(failure("IO_ERROR"));
  }
  return true;
}

/** One-shot document selection for applications declaring file.picker. */
export const picker = Object.freeze({
  /**
   * Call synchronously from the directly activated button's onClick handler.
   * @param options - Feed text accepts one UTF-8 .xml, .rss or .atom file up to 2 MiB.
   * @returns A Promise resolving to the text or an explicit result such as CANCELLED.
   */
  async pickText(options: { readonly kind: "feed" }): Promise<PickTextResult> {
    if (!options || typeof options !== "object") return failure("INVALID_ARGUMENT");
    try {
      const fields = Reflect.ownKeys(options);
      if (fields.length !== 1 || fields[0] !== "kind" || options.kind !== "feed") return failure("INVALID_ARGUMENT");
    } catch {
      return failure("INVALID_ARGUMENT");
    }
    if (pending) return failure("BUSY");
    try {
      const call: unknown = Reflect.get(globalThis, "__cavettoCapabilityCall");
      if (typeof call !== "function") return failure("UNSUPPORTED_CAPABILITY");
      const existing: unknown = Reflect.get(globalThis, "__cavettoReceive");
      if (existing !== receive && (existing !== undefined
        || !Reflect.defineProperty(globalThis, "__cavettoReceive", { value: receive }))) {
        return failure("UNSUPPORTED_CAPABILITY");
      }
      const reply: unknown = call("file.picker", "pickText", "feed");
      if (!reply || typeof reply !== "object" || !("status" in reply)) return failure("IO_ERROR");
      if (reply.status === "denied") return failure("DENIED");
      if (reply.status === "unsupported") return failure("UNSUPPORTED_CAPABILITY");
      if (reply.status === "busy") return failure("BUSY");
      if (reply.status !== "pending" || !("requestId" in reply)) return failure("IO_ERROR");
      const id = reply.requestId;
      if (typeof id !== "number" || !Number.isInteger(id) || id < 1 || id > 0xffffffff) return failure("IO_ERROR");
      return new Promise(resolve => { pending = { requestId: id, resolve }; });
    } catch {
      return failure("IO_ERROR");
    }
  },
});
