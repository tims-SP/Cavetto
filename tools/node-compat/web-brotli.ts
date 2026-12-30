// Spec: docs/specs/node-compat.md
// Only the Node-enabled WASI bootstrap installs this realm-local codec.
type Reply = Uint8Array | {ok: number | null} | {error: string};
type Request = ["open", boolean] | ["write", number, boolean] | ["close", number];
const host = globalThis as {__cavettoBrotli?: (meta: string, input: Uint8Array) => Reply};
const binding = Object.hasOwn(host, "__cavettoBrotli") ? host.__cavettoBrotli : undefined;
delete host.__cavettoBrotli;
export const hasBrotli = typeof binding === "function";

const empty = new Uint8Array();
const stringify = JSON.stringify;
const setPrototypeOf = Object.setPrototypeOf;
const hasOwn = Object.hasOwn;
function call(request: Request, input: Uint8Array = empty) {
  if (!binding) throw Object.assign(new Error("Web Brotli unavailable"), {code: "ERR_INVALID_STATE"});
  // User-defined Array.prototype.toJSON must not see or redirect a slot.
  const reply = binding(stringify(setPrototypeOf(request, null)), input);
  if ("error" in reply && hasOwn(reply, "error")) {
    const code = /^([A-Z0-9_]+):/.exec(reply.error)?.[1] || "EIO";
    throw Object.assign(new Error(reply.error), {code});
  }
  return reply;
}

function closeSlot(id: number) {
  try {
    call(["close", id]);
  } catch {
    // Cleanup must preserve the original error if the realm is retiring.
  }
}
const collected = typeof FinalizationRegistry === "function" ? new FinalizationRegistry(closeSlot) : null;
const track = collected?.register.bind(collected);
const untrack = collected?.unregister.bind(collected);

// A reader or writer can outlive the public CompressionStream wrapper.
// Keep ownership with the transformer and allocate only on its first write.
export class WebBrotliStream {
  #id: number | undefined;
  #closed = false;
  readonly #decode: boolean;

  constructor(decode: boolean) {
    this.#decode = decode;
  }

  write(chunk: Uint8Array, flag: number): Uint8Array {
    if (this.#closed) throw Object.assign(new Error("Codec stream closed"), {code: "ECANCELED"});
    if (this.#id === undefined) {
      const slot = call(["open", this.#decode]);
      if (!("ok" in slot) || typeof slot.ok !== "number") throw new Error("Invalid Brotli slot");
      this.#id = slot.ok;
      track?.(this, this.#id, this);
    }
    const finish = flag === 2;
    const output = call(["write", this.#id, finish], chunk);
    if (!(output instanceof Uint8Array)) throw new Error("Invalid Brotli output");
    if (finish) this.#release(true);
    return output;
  }

  close() {
    this.#release(false);
  }

  #release(finished: boolean) {
    this.#closed = true;
    if (this.#id === undefined) return;
    untrack?.(this);
    // A successful finish consumes the slot. On failure the shared submit
    // path also closes it, including when JS transfer failed before dispatch.
    if (!finished) closeSlot(this.#id);
    this.#id = undefined;
  }
}
