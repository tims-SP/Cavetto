// Spec: docs/specs/node-compat.md
import {isByteArray, outOfRange, rawBytes, typedByteLength} from "./buffer-read.ts";
import {received} from "./argument-errors.ts";

function invalidArgType(name: string, value: unknown): TypeError {
  return Object.assign(
    new TypeError(`The "${name}" argument must be an instance of Buffer or Uint8Array. Received ${received(value)}`),
    {code: "ERR_INVALID_ARG_TYPE"}
  );
}

function invalidNumber(name: string, value: unknown): TypeError {
  return Object.assign(
    new TypeError(`The "${name}" argument must be of type number. Received ${received(value)}`),
    {code: "ERR_INVALID_ARG_TYPE"}
  );
}

function bytes(value: unknown, name: string): Uint8Array {
  if (!isByteArray(value)) throw invalidArgType(name,value);
  return value;
}

function bounds(value: unknown, name: string, max: number, fallback: number = max): number {
  if (value === undefined) return fallback;
  if (typeof value !== "number") throw invalidNumber(name, value);
  if (!Number.isInteger(value)) throw outOfRange(name,"an integer",value);
  if (value < 0 || value > max) {
    throw outOfRange(name, `>= 0 && <= ${max}`, value);
  }
  return value;
}

function compareBytes(
  source: Uint8Array,
  target: Uint8Array,
  targetStart: number = 0,
  targetEnd: number = Infinity,
  sourceStart: number = 0,
  sourceEnd: number = Infinity
): number {
  const a = rawBytes(source);
  const b = rawBytes(target);
  const aEnd = Math.min(sourceEnd, a.length);
  const bEnd = Math.min(targetEnd, b.length);
  const aLength = Math.max(0, aEnd - sourceStart);
  const bLength = Math.max(0, bEnd - targetStart);
  if (aLength === 0 || bLength === 0) {
    if (aLength === 0 && bLength === 0) return 0;
    return aLength === 0 ? -1 : 1;
  }
  const common = Math.min(aLength, bLength);
  for (let i = 0; i < common; i++) {
    const x = a[sourceStart + i]!;
    const y = b[targetStart + i]!;
    if (x !== y) return x < y ? -1 : 1;
  }
  if (aLength === bLength) return 0;
  return aLength < bLength ? -1 : 1;
}

function compare(this: Uint8Array, target: unknown, targetStart?: number, targetEnd?: number, sourceStart?: number, sourceEnd?: number) {
  const other = bytes(target,"target");
  if (arguments.length === 1) return compareBytes(this,other);
  const ts = bounds(targetStart,"targetStart",Number.MAX_SAFE_INTEGER,0);
  const te = bounds(targetEnd,"targetEnd",other.length);
  const ss = bounds(sourceStart,"sourceStart",Number.MAX_SAFE_INTEGER,0);
  const se = bounds(sourceEnd,"sourceEnd",this.length);
  if (ss >= se) return ts >= te ? 0 : -1;
  if (ts >= te) return 1;
  return compareBytes(this,other,ts,te,ss,se);
}

function staticCompare(buf1: unknown, buf2: unknown) {
  const a = bytes(buf1,"buf1");
  const b = bytes(buf2,"buf2");
  if (a === b) return 0;
  return compareBytes(a,b);
}

function equals(this: Uint8Array, other: unknown) {
  const target = bytes(other,"otherBuffer");
  if (this === target) return true;
  const len = typedByteLength(this);
  if (len !== typedByteLength(target)) return false;
  return len === 0 || compareBytes(this,target) === 0;
}

function toIndex(n: number | undefined, d: number): number {
  if (n === undefined) return d;
  if (Number.isInteger(n)) return n;
  const f = Math.floor(+n);
  return Number.isSafeInteger(f) ? f : 0;
}

function copy(this: Uint8Array, target:unknown, targetStart?:number, sourceStart?:number, sourceEnd?:number) {
  if (!ArrayBuffer.isView(this)) throw invalidArgType("source",this);
  if (!ArrayBuffer.isView(target)) throw invalidArgType("target",target);
  const len = this.byteLength;
  const to = toIndex(targetStart, 0);
  if (to < 0) throw outOfRange("targetStart", ">= 0", to);
  const from = toIndex(sourceStart, 0);
  if (from < 0 || from > len) throw outOfRange("sourceStart", ">= 0 && <= " + len, from);
  const end = toIndex(sourceEnd, len);
  if (end < 0) throw outOfRange("sourceEnd", ">= 0", end);
  const count = Math.min(end - from, len - from, target.byteLength - to);
  if (count <= 0) return 0;
  // A full copy to a byte array uses element conversion, partial copies use raw bytes.
  if (from === 0 && count === len && isByteArray(target)) {
    Uint8Array.prototype.set.call(target, this, to);
    return len;
  }
  const src = rawBytes(this);
  const dst = rawBytes(target);
  const available = Math.min(count, src.length - from, dst.length - to);
  if (available <= 0) return 0;
  Uint8Array.prototype.set.call(dst, new Uint8Array(src.buffer, src.byteOffset + from, available), to);
  return available;
}

export function installBufferCompare(Buffer: typeof import("node:buffer").Buffer) {
  for (const [name,fn] of [["compare",staticCompare],["compare",compare],["equals",equals],["copy",copy]] as const) {
    Object.defineProperty(fn,"name",{value:name,configurable:true});
  }
  Object.assign(Buffer,{compare:staticCompare});
  Object.assign(Buffer.prototype,{compare,equals,copy});
}
