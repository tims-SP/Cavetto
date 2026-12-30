// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {TransformStream, ReadableStream, type TransformStreamDefaultController} from "web-streams-polyfill";
import {codecBytes, codecOutputLimit} from "./codec-options.ts";

declare const __CAVETTO_WEB__: boolean;
declare const __CAVETTO_CHILD__: boolean;
// Neither Web Preview nor an ordinary Worker owns the application task
// bridge. Without the WASI binding only the pako formats are available.
const provider: typeof import("./web-portable-codec.ts") | typeof import("./native-codec-stream.ts") =
  __CAVETTO_WEB__ || (typeof __CAVETTO_CHILD__ !== "undefined" && __CAVETTO_CHILD__)
    ? require("./web-portable-codec.ts") : require("./native-codec-stream.ts");

const formats = new Map<string, readonly [string, string]>([
  ["gzip",["gzip","gunzip"]],["deflate",["deflate","inflate"]],
  ["deflate-raw",["deflateRaw","inflateRaw"]],["brotli",["brotliCompress","brotliDecompress"]],
]);
const limit = codecOutputLimit(undefined);

function codec(value: unknown, decode: boolean) {
  const name = decode ? "DecompressionStream" : "CompressionStream";
  const prefix = "Failed to construct '" + name + "': 1st argument ";
  if (typeof value === "symbol") {
    throw Object.assign(new TypeError(prefix + "is a Symbol and cannot be converted to a string."),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
  // Web IDL enum conversion uses the string hint exactly once. Propagate
  // exceptions from user-defined conversion without replacing the error.
  const format = `${value}`;
  const names = formats.get(format);
  if (!names || (format === "brotli" && "portableCodec" in provider && !provider.hasWebCodecs)) {
    throw Object.assign(new TypeError(prefix + "'" + format + "' is not a valid enum value of type CompressionFormat."),
      {code: "ERR_INVALID_ARG_VALUE"});
  }
  let size = 0;
  function input(value: unknown) {
    if (value === null) throw Object.assign(new TypeError("Expected a BufferSource"), {code: "ERR_STREAM_NULL_VALUES"});
    if (typeof value === "string" && Buffer.byteLength(value) > limit - size) {
      throw Object.assign(new RangeError("Compression input limit"), {code: "EFBIG"});
    }
    const bytes = codecBytes(value);
    if (!(bytes.buffer instanceof ArrayBuffer)) {
      throw Object.assign(new TypeError("Expected a BufferSource"), {code: "ERR_INVALID_ARG_TYPE"});
    }
    size += bytes.length;
    if (size > limit) throw Object.assign(new RangeError("Compression input limit"), {code: "EFBIG"});
    return bytes;
  }

  if ("portableCodec" in provider && format !== "brotli") {
    return provider.portableCodec(format, decode, limit, input);
  }
  const operation = names[decode ? 1 : 0];
  const native = "portableCodec" in provider ? new provider.WebCodecStream(decode) : new provider.NativeCodecStream({
    method: format === "brotli" ? operation : "web." + operation,
    maxOutputLength: limit,
    rejectGarbageAfterEnd: true,
  });
  let cancelled = false;
  async function submit(value: unknown, finish: boolean, controller: TransformStreamDefaultController<Uint8Array>) {
    try {
      const chunk = finish ? new Uint8Array() : input(value);
      if (!finish && !chunk.length) return;
      const output = await native.write(chunk, finish ? 2 : 0);
      if (!cancelled && output.length) controller.enqueue(output);
    } catch (cause) {
      native.close();
      if (cancelled) return;
      const code = (cause as NodeJS.ErrnoException)?.code;
      if (decode && (code === "Z_DATA_ERROR" || code === "Z_BUF_ERROR" || code === "ERR_TRAILING_JUNK_AFTER_STREAM_END")) {
        throw new TypeError("Invalid compressed data", {cause});
      }
      throw cause;
    }
  }
  // Serialize both WASI writes and Linux tasks behind readable backpressure.
  return new TransformStream<unknown, Uint8Array>({
    transform(value, controller) { return submit(value, false, controller); },
    flush(controller) { return submit(undefined, true, controller); },
    cancel() {
      cancelled = true;
      native.close();
    },
  }, undefined, {highWaterMark: 1});
}
export class CompressionStream {
  readonly #stream;
  constructor(format: string) { this.#stream = codec(format, false); }
  get readable() { return this.#stream.readable; }
  get writable() { return this.#stream.writable; }
}
export class DecompressionStream {
  readonly #stream;
  constructor(format: string) { this.#stream = codec(format, true); }
  get readable() { return this.#stream.readable; }
  get writable() { return this.#stream.writable; }
}
for (const [type, name] of [
  [CompressionStream, "CompressionStream"], [DecompressionStream, "DecompressionStream"],
] as const) {
  Object.defineProperties(type.prototype, {
    readable: {enumerable: true},
    writable: {enumerable: true},
    [Symbol.toStringTag]: {configurable: true, value: name},
  });
}
export function ReadableStreamTee<T>(stream: ReadableStream<T>) {
  return ReadableStream.prototype.tee.call(stream);
}
