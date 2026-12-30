// Spec: docs/specs/node-compat.md
import {TransformStream} from "web-streams-polyfill";
export {WebCodecStream, hasWebCodecs} from "./web-codec-stream.ts";

// pako 1.0.11 is also the provider for the portable node:zlib module.
interface Codec {
  onData(chunk: Uint8Array): void;
  onEnd(status: number): void;
  readonly ended: boolean;
  push(chunk: Uint8Array, mode: boolean | 2): boolean;
}
type CodecConstructor = new (options: {windowBits: number}) => Codec;
const {Deflate, Inflate}: {Deflate: CodecConstructor; Inflate: CodecConstructor} = require("pako");

export function portableCodec(
  format: string,
  decode: boolean,
  limit: number,
  input: (value: unknown) => Uint8Array,
): TransformStream<unknown, Uint8Array> {
  // Explicit wrapper selection prevents gzip and zlib auto-detection.
  const windowBits = format === "gzip" ? 31 : format === "deflate-raw" ? -15 : 15;
  const codec = new (decode ? Inflate : Deflate)({windowBits});
  let ended = false;
  let produced = 0;

  const Z_SYNC_FLUSH = 2;
  function push(chunk: Uint8Array, mode: boolean | 2) {
    if (ended || !codec.push(chunk, mode)) {
      throw new TypeError(decode ? "Invalid compressed data" : "Compression failed");
    }
    if (decode) ended = codec.ended;
  }

  return new TransformStream<unknown, Uint8Array>({
    start(controller) {
      codec.onData = chunk => {
        if (chunk.length > limit - produced) {
          throw Object.assign(new RangeError("Compression output limit"), {code: "ERR_BUFFER_TOO_LARGE"});
        }
        produced += chunk.length;
        if (chunk.length) controller.enqueue(chunk);
      };
      codec.onEnd = status => {
        // Inflate also reports success on intermediate sync flushes.
        if (!decode) ended = status === 0;
      };
    },
    transform(value) {
      const bytes = input(value);
      if (!bytes.length) return;
      // Feed the final byte separately. If the member ends earlier in
      // this write, a remaining byte must be rejected as trailing data.
      if (decode && bytes.length > 1) {
        push(bytes.subarray(0, -1), false);
        push(bytes.subarray(-1), Z_SYNC_FLUSH);
      } else {
        push(bytes, decode ? Z_SYNC_FLUSH : false);
      }
    },
    flush() {
      // Inflate.push(..., true) can report success on truncated input.
      // Only codec.ended after a successful non-finishing push proves completion.
      if (!decode) push(new Uint8Array(), true);
      if (!ended) throw new TypeError("Incomplete compressed data");
    },
  }, undefined, {highWaterMark: 1});
}
