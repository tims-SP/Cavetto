// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {TransformStream, ReadableStream} from "web-streams-polyfill";
import {codecBytes, codecOutputLimit} from "./codec-options.ts";

declare const __CAVETTO_WEB__: boolean;
// Keep the native task bridge out of the Web Preview bootstrap.
const provider: typeof import("./web-portable-codec.ts") | typeof import("./bridge.cjs") =
  __CAVETTO_WEB__ ? require("./web-portable-codec.ts") : require("./bridge.cjs");

const formats = new Map([
  ["gzip",["gzip","gunzip"]],["deflate",["deflate","inflate"]],
  ["deflate-raw",["deflateRaw","inflateRaw"]],["brotli",["brotliCompress","brotliDecompress"]],
]);
const limit = codecOutputLimit(undefined);

function codec(format: string, decode: boolean) {
  const names = formats.get(format);
  if (!names || (__CAVETTO_WEB__ && format === "brotli")) {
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

  if ("portableCodec" in provider) return provider.portableCodec(format, decode, limit, input);
  // The native worker accepts a single bounded member at close.
  const {taskAsync} = provider;
  const task = decode ? "zlib.web."+names[1] : "zlib."+names[0];
  const chunks: Uint8Array[] = [];
  return new TransformStream<unknown,Uint8Array>({
    transform(value) {
      const chunk = input(value);
      if (chunk.length) chunks.push(new Uint8Array(chunk));
    },
    cancel() { chunks.length = 0; },
    async flush(controller) {
      const data = Buffer.concat(chunks,size);
      chunks.length = 0;
      try {
        const output: Uint8Array = await taskAsync(task,[-1,limit],data);
        if (output.length) controller.enqueue(output);
      } catch (cause) {
        if (decode && (cause as NodeJS.ErrnoException).code === "Z_DATA_ERROR")
          throw new TypeError("Invalid compressed data",{cause});
        throw cause;
      }
    },
  },undefined,{highWaterMark:1});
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
