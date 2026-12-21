// Spec: docs/specs/node-compat.md
// Buffer's low-level codecs operate on byte offsets, even for a borrowed
// method on another ArrayBufferView. Keep their bounds rules separate from
// the clamping done by public write() and toString().
import {Buffer, kMaxLength} from "buffer";
import {received} from "./argument-errors.ts";
import {installBufferConcat} from "./buffer-concat.ts";
import {installBufferSearch} from "./buffer-search.ts";
import {installBufferCompare} from "./buffer-compare.ts";

const codecs = ["ascii","base64","base64url","hex","latin1","ucs2","utf8"] as const;
type Codec = typeof codecs[number];

function invalidSource(value: unknown): never {
  throw Object.assign(new TypeError('The first argument must be of type string or an instance of Buffer, ArrayBuffer, or Array or an Array-like Object. Received ' + received(value)),{code:"ERR_INVALID_ARG_TYPE"});
}
const getBufferSize = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,"byteLength")!.get!;

function encoding(input: unknown): Codec {
  const name = String(input).toLowerCase();
  switch (name) {
    case "ucs-2": case "utf16le": case "utf-16le": return "ucs2";
    case "utf-8": return "utf8";
    case "binary": return "latin1";
    case "ascii": case "base64": case "base64url": case "hex":
    case "latin1": case "ucs2": case "utf8": return name;
    default: throw Object.assign(new TypeError("Unknown encoding: " + String(input)), {code:"ERR_UNKNOWN_ENCODING"});
  }
}
function outOfBounds(key: string): never {
  throw Object.assign(new RangeError('"'+key+'" is outside of buffer bounds'), {code:"ERR_BUFFER_OUT_OF_BOUNDS"});
}
function index(value: number) {
  const n = Math.trunc(value) || 0;
  if (n < 0) throw Object.assign(new RangeError("Index out of range"), {code:"ERR_OUT_OF_RANGE"});
  return n;
}
function validate(n: number, key: string, max: number) {
  if (typeof n !== "number") throw Object.assign(new TypeError('The "' + key + '" argument must be of type number.'), {code:"ERR_INVALID_ARG_TYPE"});
  if (!Number.isInteger(n) || n < 0 || n > max) {
    const expected = Number.isInteger(n) ? ">= 0 && <= " + max : "an integer";
    throw Object.assign(new RangeError('The value of "'+key+'" is out of range. It must be '+expected+'. Received '+n), {code:"ERR_OUT_OF_RANGE"});
  }
}
function bytes(view: ArrayBufferView) {
  if (!ArrayBuffer.isView(view)) throw Object.assign(new TypeError("argument must be a buffer"), {code:"ERR_INVALID_ARG_TYPE"});
  if (Buffer.isBuffer(view)) return view;
  return Buffer.from(view.buffer, view.byteOffset, view.byteLength);
}
function nibble(c: number) {
  c &= 255;
  if (c >= 48 && c <= 57) return c - 48;
  c |= 32;
  return c >= 97 && c <= 102 ? c - 87 : -1;
}

export function installBufferCodecs() {
  const encoder = new TextEncoder();
  const decoder = new TextDecoder("utf-8", {ignoreBOM:true});
  const proto = Buffer.prototype;
  const {write:originalWrite, toString:originalString} = proto;
  const {from, byteLength, isEncoding} = Buffer;
  const url = (value: unknown) => typeof value === "string" && value.toLowerCase() === "base64url";
  const shared = (value: unknown): value is SharedArrayBuffer =>
    typeof SharedArrayBuffer !== "undefined" && value instanceof SharedArrayBuffer;
  Object.assign(Buffer, {
    isEncoding(value: string) { return url(value) || isEncoding(value); },
    byteLength(value: Parameters<typeof Buffer.byteLength>[0], enc?: BufferEncoding) {
      return shared(value) ? value.byteLength : byteLength(value, url(enc) ? "base64" : enc);
    },
    from(value: unknown, enc?: BufferEncoding | number, len?: number) {
      if (typeof value === "string") {
        if (value.length >= 16384 && (enc === undefined || enc === "utf8" || enc === "utf-8")) {
          return from(encoder.encode(value));
        }
        if (url(enc)) return from(value,"base64");
      }
      if (value === null || (typeof value !== "string" && typeof value !== "object")) invalidSource(value);
      if (value instanceof ArrayBuffer) {
        let size = 0;
        try {
          size = getBufferSize.call(value) as number;
        } catch {
          invalidSource(value);
        }
        let offset = +(enc ?? 0);
        if (Number.isNaN(offset)) offset = 0;
        if (offset <= -1) throw new RangeError("Start offset " + offset + " is outside the bounds of the buffer");
        if (offset > size) outOfBounds("offset");
        if (len === undefined) return from(value,Math.trunc(offset));
        let length = +len;
        if (Number.isNaN(length) || length < 0) length = 0;
        if (length > size - offset) outOfBounds("length");
        offset = Math.trunc(offset);
        length = Math.trunc(length);
        return from(value, offset, length);
      }
      try {
        return Reflect.apply(from, Buffer, [value,enc,len]) as Buffer;
      } catch (error) {
        if (error instanceof TypeError && error.message.startsWith("The first argument must be one of type")) invalidSource(value);
        throw error;
      }
    }
  });

  function slice(buf: Buffer, codec: Codec, start: number, end: number) {
    if (end <= start) return "";
    if (end > buf.byteLength) throw Object.assign(new RangeError("Index out of range"), {code:"ERR_OUT_OF_RANGE"});
    if (codec === "utf8") return decoder.decode(new Uint8Array(buf.buffer,buf.byteOffset+start,end-start));
    if (codec === "base64url") {
      return originalString.call(buf,"base64",start,end).replaceAll("+","-").replaceAll("/","_").replace(/=+$/, "");
    }
    return originalString.call(buf,codec,start,end);
  }

  function writeBytes(buf: Buffer, codec: Codec, text: string, offset: number, length: number | undefined) {
    const size = buf.byteLength;
    if (codec === "utf8" || codec === "ascii" || codec === "latin1") {
      offset = offset === undefined ? 0 : Number(offset);
      if (offset < 0 || offset > size) outOfBounds("offset");
      length = length === undefined ? size-offset : Number(length);
      if (length < 0 || length > size-offset) outOfBounds("length");
    }
    if (typeof text !== "string") throw Object.assign(new TypeError("argument must be a string"), {code:"ERR_INVALID_ARG_TYPE"});
    offset = index(offset);
    if (offset > size) outOfBounds("offset");
    const count = Math.min(size-offset, length === undefined ? size-offset : index(length));
    if (!count || !text.length) return 0;
    if (codec === "utf8") {
      // encodeInto stops before an incomplete code point, even when more
      // bytes exist in the backing store after the requested range.
      return encoder.encodeInto(text, new Uint8Array(buf.buffer,buf.byteOffset+offset,count)).written;
    }
    if (codec === "hex") {
      let i = 0;
      for (; i < count && 2*i+1 < text.length; i++) {
        const a = nibble(text.charCodeAt(2*i)), b = nibble(text.charCodeAt(2*i+1));
        if (a < 0 || b < 0) break;
        buf[offset+i] = (a << 4) | b;
      }
      return i;
    }
    if (codec === "ucs2") {
      const units = Math.min(text.length,Math.floor(count/2));
      for (let i=0;i<units;i++) {
        const c = text.charCodeAt(i);
        buf[offset+i*2] = c;
        buf[offset+i*2+1] = c >>> 8;
      }
      return 2*units;
    }
    if (codec === "ascii" || codec === "latin1") {
      const size = Math.min(text.length,count);
      for (let i=0;i<size;i++) buf[offset+i] = text.charCodeAt(i);
      return size;
    }
    return originalWrite.call(buf,text,offset,count,"base64");
  }

  for (const codec of codecs) {
    Object.assign(proto, {
      [codec+"Slice"](this: ArrayBufferView, start: number, end: number) {
        const buf = bytes(this);
        if (buf.byteLength === 0) return "";
        return slice(buf,codec,index(start),end === undefined ? buf.byteLength : index(end));
      },
      [codec+"Write"](this: ArrayBufferView, text: string, offset: number, length: number) {
        return writeBytes(bytes(this),codec,text,offset,length);
      }
    });
  }
  // Native methods can be borrowed by a Uint8Array. Reuse the backing
  // bytes without changing that object's prototype or copying its contents.
  const {copy, inspect} = proto;
  const methods = new Map<object,object>();
  for (const key of Object.keys(proto)) {
    if (!["includes","indexOf","lastIndexOf"].includes(key) && !/^(read|write)(Big)?(U?Int|Uint|Float|Double)/.test(key)) continue;
    const method: unknown = Reflect.get(proto,key);
    if (typeof method !== "function") continue;
    const wrapped = function(this: Uint8Array, ...args: unknown[]) {
      return Reflect.apply(method,bytes(this),args);
    };
    Object.defineProperties(wrapped,{name:{value:method.name},length:{value:method.length}});
    if (!methods.has(method)) methods.set(method,wrapped);
    Reflect.set(proto,key,methods.get(method));
  }
  function inspectBytes(this: Uint8Array) {
    const text = inspect.call(bytes(this));
    return Buffer.isBuffer(this) ? text : text.replace("<Buffer","<Uint8Array");
  }
  function toString(this: ArrayBufferView, enc?: BufferEncoding, start?: number, end?: number) {
    const buf = bytes(this);
    const a = Math.max(0,Math.trunc(start ?? 0) || 0);
    if (a >= buf.length) return "";
    const b = end === undefined ? buf.length : Math.min(buf.length, Math.trunc(end) || 0);
    if (b <= a) return "";
    return slice(buf,enc === undefined ? "utf8" : encoding(enc),a,b);
  }
  Object.assign(proto, {
    readBigUint64LE: proto.readBigUInt64LE, readBigUint64BE: proto.readBigUInt64BE,
    writeBigUint64LE: proto.writeBigUInt64LE, writeBigUint64BE: proto.writeBigUInt64BE,
    toString, toLocaleString:toString,
    inspect:inspectBytes, [Symbol.for("nodejs.util.inspect.custom")]:inspectBytes,
    copy(this: Uint8Array, target: Uint8Array, targetStart?:number, start?:number,end?:number) {
      return copy.call(bytes(this),bytes(target),targetStart,start,end);
    },
    slice(this: Uint8Array, start?:number, end?:number) { return this.subarray(start,end); },
    subarray(this: Uint8Array, start?: number, end?: number) {
      const part = Uint8Array.prototype.subarray.call(this,start,end);
      return Object.setPrototypeOf(part,proto) as Buffer;
    },
    write(this: ArrayBufferView, text: string, offset?: number | BufferEncoding, length?: number | BufferEncoding, enc?: BufferEncoding) {
      const buf = bytes(this);
      if (offset === undefined) return writeBytes(buf,"utf8",text,0,buf.byteLength);
      if (typeof offset === "string" && length === undefined) {
        enc = offset;
        offset = 0;
      }
      if (typeof offset !== "number") throw Object.assign(new TypeError('The "offset" argument must be of type number.'),{code:"ERR_INVALID_ARG_TYPE"});
      validate(offset,"offset",buf.byteLength);
      if (typeof length === "string") { enc = length; length = undefined; }
      if (length !== undefined) validate(length,"length",buf.byteLength);
      return writeBytes(buf,enc ? encoding(enc) : "utf8",text,offset,Math.min(length ?? buf.byteLength,buf.byteLength-offset));
    }
  });
  installBufferCompare(Buffer);
  installBufferConcat(Buffer, kMaxLength);
  installBufferSearch(Buffer);
}
