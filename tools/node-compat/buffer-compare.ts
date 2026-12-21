// Spec: docs/specs/node-compat.md
import {outOfRange} from "./buffer-read.ts";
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
  if (!(value instanceof Uint8Array)) throw invalidArgType(name,value);
  return value;
}

function bounds(value: unknown, name: string, max: number, fallback: number): number {
  if (value === undefined) return fallback;
  if (typeof value !== "number") throw invalidNumber(name, value);
  if (!Number.isInteger(value)) throw outOfRange(name,"an integer",value);
  if (value < 0 || value > max) {
    throw outOfRange(name, `>= 0 && <= ${max}`, value);
  }
  return value;
}

function bytesOf(view: ArrayBufferView): Uint8Array {
  return new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
}

function compareBytes(
  source: ArrayBufferView,
  target: ArrayBufferView,
  targetStart: number,
  targetEnd: number,
  sourceStart: number,
  sourceEnd: number
): number {
  const a = bytesOf(source);
  const b = bytesOf(target);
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
  return compareBytes(this,other,
    bounds(targetStart,"targetStart",Number.MAX_SAFE_INTEGER,0),
    bounds(targetEnd,"targetEnd",other.byteLength,other.byteLength),
    bounds(sourceStart,"sourceStart",Number.MAX_SAFE_INTEGER,0),
    bounds(sourceEnd,"sourceEnd",this.byteLength,this.byteLength));
}

function staticCompare(buf1: unknown, buf2: unknown) {
  const a = bytes(buf1,"buf1");
  const b = bytes(buf2,"buf2");
  return compareBytes(a,b,0,b.byteLength,0,a.byteLength);
}

function equals(this: Uint8Array, other: unknown) {
  return staticCompare(this,bytes(other,"otherBuffer")) === 0;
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
  if (from === 0 && count === len && target instanceof Uint8Array) {
    Uint8Array.prototype.set.call(target, this, to);
    return len;
  }
  const src = new Uint8Array(this.buffer, this.byteOffset + from, count);
  const dst = new Uint8Array(target.buffer, target.byteOffset + to, count);
  Uint8Array.prototype.set.call(dst, src, 0);
  return count;
}

export function installBufferCompare(Buffer: typeof import("node:buffer").Buffer) {
  for (const [name,fn] of [["compare",staticCompare],["compare",compare],["equals",equals],["copy",copy]] as const) {
    Object.defineProperty(fn,"name",{value:name,configurable:true});
  }
  Object.assign(Buffer,{compare:staticCompare});
  Object.assign(Buffer.prototype,{compare,equals,copy});
}
