// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";
import {inspect} from "node:util";
import {invalidArgType, outOfRange} from "./buffer-read.ts";

const byteLength = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), "byteLength")!.get!;
const MAX = Number.MAX_SAFE_INTEGER;

function index(key: string, value: unknown, maximum: number) {
  if (typeof value !== "number") throw invalidArgType(key, value);
  if (!Number.isInteger(value)) throw outOfRange(key, "an integer", value);
  if (value < 0 || value > maximum) throw outOfRange(key, `>= 0 && <= ${maximum}`, value);
  return value;
}

export function installBufferFill(Buffer: typeof import("node:buffer").Buffer) {
  const proto = Buffer.prototype;
  function fill(this: Buffer, value?: unknown, offset?: unknown, end?: unknown, encoding?: unknown): Buffer {
    const length = this.length;
    // Missing offset selects the one-argument overload, including for explicit undefined.
    if (offset === undefined) end = encoding = undefined;
    if (typeof value === "string") {
      if (typeof offset === "string") {
        encoding = offset;
        offset = end = undefined;
      } else if (typeof end === "string") {
        encoding = end;
        end = undefined;
      }
      if (encoding != null && typeof encoding !== "string") {
        throw Object.assign(new TypeError('The "encoding" argument must be of type string. Received ' + received(encoding)),
          {code: "ERR_INVALID_ARG_TYPE"});
      }
      if (encoding && !Buffer.isEncoding(encoding)) {
        throw Object.assign(new TypeError("Unknown encoding: " + encoding), {code: "ERR_UNKNOWN_ENCODING"});
      }
    }
    const from = offset === undefined ? 0 : index("offset", offset, MAX);
    const to = end === undefined ? length : index("end", end, length);
    if (to <= from) return this;
    // Public length can be shadowed. Validate before writing and keep all
    // operations on the real typed array, including for pooled subviews.
    if (to > byteLength.call(this)) {
      throw Object.assign(new RangeError("Attempt to access memory outside buffer bounds"), {code: "ERR_BUFFER_OUT_OF_BOUNDS"});
    }
    if (!ArrayBuffer.isView(value) && (typeof value !== "string" || !value)) {
      Uint8Array.prototype.fill.call(this, value as number, from, to);
      return this;
    }
    const pattern = typeof value === "string" ? Buffer.from(value, (encoding || "utf8") as BufferEncoding)
      : new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
    if (pattern.length === 0) {
      throw Object.assign(new TypeError(
        `The argument 'value' is invalid. Received ${inspect(value)}`),
        {code: "ERR_INVALID_ARG_VALUE"});
    }
    const n = pattern.length, size = to - from;
    // TypedArray#set snapshots an overlapping seed before repeating it.
    const seed = n <= size ? pattern : pattern.subarray(0, size);
    Uint8Array.prototype.set.call(this, seed, from);
    let written = Math.min(n, size);
    while (written < size) {
      const chunk = Math.min(written, size - written);
      Uint8Array.prototype.copyWithin.call(this, from + written, from, from + chunk);
      written += chunk;
    }
    return this;
  }
  Object.defineProperties(fill, {
    length: {value: 4, configurable: true},
    name: {value: "fill", configurable: true},
  });
  Object.defineProperty(proto, "fill", {value: fill, writable: true, enumerable: true, configurable: true});
}
