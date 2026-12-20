// Spec: docs/specs/node-compat.md. Native jobs own the codec and input limit.
// The stream collects a single bounded member and emits its result on close.
import {TransformStream, ReadableStream} from "web-streams-polyfill";
import {taskAsync} from "./bridge.cjs";

const formats = new Map([
  ["gzip",["gzip","gunzip"]],["deflate",["deflate","inflate"]],
  ["deflate-raw",["deflateRaw","inflateRaw"]],["brotli",["brotliCompress","brotliDecompress"]],
]);
const limit = 8*1024*1024;
function codec(format: string, decode: boolean) {
  const names = formats.get(format);
  if (!names) throw Object.assign(new TypeError("Invalid compression format"),{code:"ERR_INVALID_ARG_VALUE"});
  const task = decode ? "zlib.web."+names[1] : "zlib."+names[0];
  let size = 0;
  const chunks: Uint8Array[] = [];
  return new TransformStream<unknown,Uint8Array>({
    transform(value) {
      let chunk: Uint8Array;
      if (typeof value === "string") chunk = Buffer.from(value);
      else if (value instanceof ArrayBuffer) chunk = new Uint8Array(value);
      else if (ArrayBuffer.isView(value) && value.buffer instanceof ArrayBuffer)
        chunk = new Uint8Array(value.buffer,value.byteOffset,value.byteLength);
      else throw Object.assign(new TypeError("Expected a BufferSource"), {
        code:value === null ? "ERR_STREAM_NULL_VALUES" : "ERR_INVALID_ARG_TYPE",
      });
      size += chunk.length;
      if (size > limit) throw Object.assign(new RangeError("Compression input limit"),{code:"EFBIG"});
      if (chunk.length) chunks.push(chunk.slice());
    },
    async flush(controller) {
      const input = Buffer.concat(chunks,size);
      chunks.length = 0;
      try {
        const output: Uint8Array = await taskAsync(task,[-1,limit],input);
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
