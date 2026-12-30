// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";
import {isByteArray, rawBytes} from "./buffer-read.ts";

function invalidValue(value: unknown): never {
  throw Object.assign(new TypeError('The "value" argument must be one of type number or string or an instance of Buffer or Uint8Array. Received ' + received(value)), {code:"ERR_INVALID_ARG_TYPE"});
}

function invalidBuffer(value: unknown): never {
  throw Object.assign(new TypeError('The "buffer" argument must be an instance of Buffer, TypedArray, or DataView. Received ' + received(value)), {code:"ERR_INVALID_ARG_TYPE"});
}

const protoIndexOf = Uint8Array.prototype.indexOf;
const protoLastIndexOf = Uint8Array.prototype.lastIndexOf;

export function installBufferSearch(Buffer: typeof import("node:buffer").Buffer) {
  const proto = Buffer.prototype;
  const {from, isEncoding} = Buffer;

  function coerceOffset(offset: number, size: number, reverse: boolean): number {
    const n = Math.trunc(offset);
    if (n < 0) return reverse ? size+n : Math.max(0, size+n);
    return Math.min(n, size);
  }

  function coerceEnd(end: unknown, size: number): number {
    if (end === undefined || end === null) return size;
    let n = Math.trunc(Number(end)) || 0;
    if (n < 0) return 0;
    if (n > size) return size;
    return n;
  }

  function search(
    this: Uint8Array,
    value: unknown,
    offset: unknown,
    end: unknown,
    enc: unknown,
    reverse: boolean
  ): number {
    if (!ArrayBuffer.isView(this)) invalidBuffer(this);
    if (typeof end === "string") { enc = end; end = this.length; }
    else if (end === undefined) end = this.length;
    if (typeof offset === "string") {
      enc = offset;
      offset = undefined;
    } else if ((offset as number) > 0x7fffffff) {
      offset = 0x7fffffff;
    } else if ((offset as number) < -0x80000000) {
      offset = -0x80000000;
    }
    let numericOffset = +(offset as number);
    if (Number.isNaN(numericOffset)) numericOffset = reverse ? (this.length || this.byteLength) : 0;
    const buf = rawBytes(this);
    const size = buf.length;
    const encoding = typeof value !== "number" && enc !== undefined ? (enc as string) + "" : undefined;
    const encodingArg = encoding !== undefined && isEncoding(encoding) ? encoding as BufferEncoding : undefined;
    let needle: Uint8Array;
    if (typeof value === "number") {
      needle = new Uint8Array([value & 0xff]);
    } else if (typeof value === "string") {
      if (enc !== undefined && encodingArg === undefined) {
        throw Object.assign(new TypeError("Unknown encoding: " + String(enc)), {code:"ERR_UNKNOWN_ENCODING"});
      }
      needle = from(value, encodingArg);
    } else if (isByteArray(value)) {
      needle = rawBytes(value);
    } else {
      invalidValue(value);
    }

    let searchEnd = coerceEnd(end, size);
    const step = typeof value !== "number" && /^(?:ucs-?2|utf-?16le)$/i.test(encodingArg ?? "") ? 2 : 1;
    if (step === 2) searchEnd -= searchEnd % 2;
    const haystackLength = step === 2 && typeof value === "string" ? size - size % 2 : size;
    let start = coerceOffset(numericOffset, haystackLength, reverse);
    if (!needle.length) return Math.max(0,Math.min(start, searchEnd));
    if (step === 2) {
      if (start < 0 || needle.length < 2 || needle.length > searchEnd) return -1;
      if (!reverse && start > searchEnd - needle.length) return -1;
      if (!reverse && typeof value === "string") start += start % 2;
      else start -= start % 2;
      if (needle.length % 2) needle = needle.subarray(0, needle.length - 1);
    }
    if (reverse) start = Math.min(start, searchEnd - needle.length);
    if (start < 0 || start > searchEnd - needle.length) return -1;
    return matcher(buf, needle, start, searchEnd, reverse, step);
  }

  function matcher(buf: Uint8Array, needle: Uint8Array, start: number, end: number, reverse: boolean, step: number): number {
    const m = needle.length;
    const first = needle[0]!;
    const locate = reverse ? protoLastIndexOf : protoIndexOf;
    const range = reverse ? buf : buf.subarray(0,end);
    let i = locate.call(range, first, start);
    while (i >= 0 && i <= end - m) {
      if (i % step === 0) {
        let j = 1;
        while (j < m && buf[i + j] === needle[j]) j++;
        if (j === m) return i;
      }
      if (reverse && i === 0) break;
      i = locate.call(range, first, i + (reverse ? -1 : 1));
    }
    return -1;
  }

  function indexOf(this: Uint8Array, value: unknown, byteOffset?: unknown, enc?: unknown, encoding?: unknown) {
    return search.call(this, value, byteOffset, enc, encoding, false);
  }
  function lastIndexOf(this: Uint8Array, value: unknown, byteOffset?: unknown, enc?: unknown, encoding?: unknown) {
    return search.call(this, value, byteOffset, enc, encoding, true);
  }
  function includes(this: Uint8Array, value: unknown, byteOffset?: unknown, enc?: unknown, encoding?: unknown) {
    return search.call(this, value, byteOffset, enc, encoding, false) !== -1;
  }
  // A constructed method reports the public function name as the invalid receiver.
  Object.defineProperty(indexOf, "name", {value:"indexOf", configurable:true});
  Object.defineProperty(lastIndexOf, "name", {value:"lastIndexOf", configurable:true});
  Object.defineProperty(includes, "name", {value:"includes", configurable:true});
  Object.assign(proto, {indexOf, lastIndexOf, includes});
}
