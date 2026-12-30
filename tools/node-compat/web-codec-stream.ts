// Spec: docs/specs/node-compat.md
import {codecOutputLimit} from "./codec-options.ts";

type Options = ConstructorParameters<typeof import("./native-codec-stream.ts").NativeCodecStream>[0];
type Count = {consumed: number; error?: string};
type Reply = Uint8Array | {ok: number | null | Count} | {error: string};
type Open = ["open", string, number, number, boolean, Record<string, number> | null, number | null];
type Request = Open | ["write", number, number, boolean, boolean] | ["consumed" | "close", number];

// Only the Node-enabled WASI bootstrap installs this realm-local codec.
const host = globalThis as {__cavettoWebCodec?: (meta: string, input: Uint8Array) => Reply};
const binding = Object.hasOwn(host, "__cavettoWebCodec") ? host.__cavettoWebCodec : undefined;
delete host.__cavettoWebCodec;
export const hasWebCodecs = typeof binding === "function";

const limit = codecOutputLimit(undefined);
const empty = new Uint8Array();
const stringify = JSON.stringify;
const {setPrototypeOf, hasOwn, create, keys} = Object;
const isInteger = Number.isInteger;
const isView = ArrayBuffer.isView;
const cancelled = () => Object.assign(new Error("Codec stream closed"), {code: "ECANCELED"});
const unsupported = (name: string) => Object.assign(new Error("Unsupported Web codec " + name), {code: "ENOTSUP"});

function openRequest(options: boolean | Options): Open {
  // Standard streams always reject trailing bytes and have no tuning API.
  if (typeof options === "boolean") {
    return ["open", options ? "brotliDecompress" : "brotliCompress", -1, limit, true, null, null];
  }
  const {method, level = -1, maxOutputLength: max, dictionary, rejectGarbageAfterEnd: reject = false,
    settings, resettable = false, pledgedSrcSize, ...extra} = options;
  const zstd = method === "zstdDecompress" || method === "zstdCompress";
  const decode = method === "brotliDecompress" || method === "zstdDecompress";
  if (!zstd && !decode && method !== "brotliCompress") throw unsupported("method");
  if (dictionary && dictionary.byteLength > limit) throw unsupported("dictionary size");
  if (!isInteger(level) || level < -1 || level > 4 || (decode && level !== -1)) throw unsupported("quality");
  if (!isInteger(max) || max < 1 || max > limit || typeof reject !== "boolean" ||
      typeof resettable !== "boolean" || keys(extra).length) throw unsupported("option");
  if (pledgedSrcSize !== undefined && (!zstd || !Number.isSafeInteger(pledgedSrcSize) || pledgedSrcSize < 0)) {
    throw unsupported("pledgedSrcSize");
  }

  // The shared Node API normalizes params. Retain only supported primitives,
  // detached from the caller and from any inherited toJSON hook.
  let params: Record<string, number> | null = null;
  if (settings !== undefined) {
    for (const key of keys(settings)) {
      const n = settings[key];
      if (n === undefined || !isInteger(n) || n < 0) throw unsupported("parameter");
      // Common parameter ranges are checked by the Node parser and the Rust
      // engine. The Worker additionally bounds synchronous Zstd search effort.
      if (zstd && key === "107" && n > 4) throw unsupported("strategy");
      (params ??= create(null))[key] = n;
    }
  }
  return ["open", method, level, max, reject, params, zstd && !decode ? pledgedSrcSize ?? null : null];
}

function call(request: Request, input: Uint8Array = empty) {
  if (!binding) throw Object.assign(new Error("Web codec unavailable"), {code: "ERR_INVALID_STATE"});
  // User-defined Array.prototype.toJSON must not see or redirect a slot.
  const reply = binding(stringify(setPrototypeOf(request, null)), input);
  if (isView(reply)) return reply;
  if ("ok" in reply && hasOwn(reply, "ok")) return reply.ok;
  if ("error" in reply && hasOwn(reply, "error")) {
    const code = /^([A-Z0-9_]+):/.exec(reply.error)?.[1] || "EIO";
    throw Object.assign(new Error(reply.error), {code});
  }
  throw new Error("Invalid Web codec response");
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
export class WebCodecStream {
  #id: number | undefined;
  #closed = false;
  #restart = false;
  #consumed = 0;
  #dictionary: Uint8Array | undefined;
  readonly #open: Open;
  readonly #count: boolean;

  constructor(options: boolean | Options) {
    this.#open = openRequest(options);
    this.#count = typeof options !== "boolean";
    // The shared Node option parser has already copied the dictionary.
    if (typeof options !== "boolean") this.#dictionary = options.dictionary;
  }

  get bytesWritten() { return this.#consumed; }
  get closed() { return this.#closed; }

  reset() {
    if (this.#closed) throw cancelled();
    this.#restart = this.#id !== undefined;
  }

  #write(chunk: Uint8Array, flag: number, keepMember: boolean): Uint8Array {
    if (this.#closed) throw cancelled();
    if (this.#id === undefined) {
      const id = call(this.#open, this.#dictionary);
      this.#dictionary = undefined;
      if (typeof id !== "number") throw new Error("Invalid Web codec slot");
      this.#id = id;
      track?.(this, id, this);
    }
    const restart = this.#restart;
    this.#restart = false;
    const finish = flag === 2;
    // Node needs the decoder's actual input position, even on FINISH. Keep
    // its counters alive through the immediate query before releasing them.
    const retain = finish && (this.#count || keepMember);
    const output = call(["write", this.#id, flag, restart, retain], chunk);
    if (!isView(output)) {
      if (output && typeof output === "object" && hasOwn(output, "error") && typeof output.error === "string") {
        this.#consumed = output.consumed;
        this.#release(true);
        throw Object.assign(new Error(output.error), {code: "ERR_TRAILING_JUNK_AFTER_STREAM_END"});
      }
      throw new Error("Invalid Web codec output");
    }
    if (this.#count) {
      const status = call(["consumed", this.#id]);
      if (!status || typeof status !== "object" || isView(status)) throw new Error("Invalid Web codec count");
      this.#consumed = status.consumed;
    }
    if (finish && !keepMember) this.#release(!retain);
    return output;
  }

  finishSync(chunk: Uint8Array, flag: number): Uint8Array {
    try {
      return this.#write(chunk, flag, false);
    } finally {
      this.close();
    }
  }

  async write(chunk: Uint8Array, flag: number, keepMember = false): Promise<Uint8Array> {
    try {
      return this.#write(chunk, flag, keepMember);
    } catch (error) {
      this.close();
      throw error;
    }
  }

  close() {
    this.#release(false);
  }

  #release(released: boolean) {
    this.#closed = true;
    this.#dictionary = undefined;
    if (this.#id === undefined) return;
    untrack?.(this);
    if (!released) closeSlot(this.#id);
    this.#id = undefined;
  }
}
