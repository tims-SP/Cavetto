// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {TransformStream, ReadableStream, type TransformStreamDefaultController} from "web-streams-polyfill";
import {codecBytes, codecOutputLimit} from "./codec-options.ts";

declare const __CAVETTO_WEB__: boolean;
// Keep the native task bridge out of the Web Preview bootstrap.
const provider: typeof import("./web-portable-codec.ts") | typeof import("./native-codec-stream.ts") =
  __CAVETTO_WEB__ ? require("./web-portable-codec.ts") : require("./native-codec-stream.ts");

const formats = new Map<string, readonly [string, string]>([
  ["gzip",["gzip","gunzip"]],["deflate",["deflate","inflate"]],
  ["deflate-raw",["deflateRaw","inflateRaw"]],["brotli",["brotliCompress","brotliDecompress"]],
]);
const limit = codecOutputLimit(undefined);

function codec(format: string, decode: boolean) {
  const names = formats.get(format);
  if (!names || (format === "brotli" && "portableCodec" in provider && !provider.hasWebCodecs)) {
    throw Object.assign(new TypeError("Invalid compression format"), {code: "ERR_INVALID_ARG_VALUE"});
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
const streams = new WeakMap<object,ReturnType<typeof codec>>();
function get(owner: object) {
  const stream = streams.get(owner);
  if (!stream) throw new TypeError("Cannot read private member from an unrelated object");
  return stream;
}
export class CompressionStream {
  constructor(format: string) {streams.set(this,codec(format,false));}
  get readable() {return get(this).readable;}
  get writable() {return get(this).writable;}
  get [Symbol.toStringTag]() {return "CompressionStream";}
}
export class DecompressionStream {
  constructor(format: string) {streams.set(this,codec(format,true));}
  get readable() {return get(this).readable;}
  get writable() {return get(this).writable;}
  get [Symbol.toStringTag]() {return "DecompressionStream";}
}
export function ReadableStreamTee<T>(stream: ReadableStream<T>) {
  return ReadableStream.prototype.tee.call(stream);
}
