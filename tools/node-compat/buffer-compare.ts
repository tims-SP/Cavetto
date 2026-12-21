// Spec: docs/specs/node-compat.md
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

function outOfRange(name: string, value: number, message: string): RangeError {
  return Object.assign(
    new RangeError(`The value of "${name}" is out of range. It must be ${message}. Received ${value}`),
    {code: "ERR_OUT_OF_RANGE"}
  );
}

function bytes(value: unknown, name: string): Uint8Array {
  if (!(value instanceof Uint8Array)) throw invalidArgType(name,value);
  return value;
}

function bounds(value: unknown, name: string, max: number, fallback: number): number {
  if (value === undefined) return fallback;
  if (typeof value !== "number") throw invalidNumber(name, value);
  if (!Number.isInteger(value)) throw outOfRange(name,value,"an integer");
  if (value < 0 || value > max) {
    throw outOfRange(name, value, `>= 0 && <= ${max}`);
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

function copyOffset(value: number, name:string, maximum?:number) {
  const n = Math.floor(value);
  if (!Number.isSafeInteger(n)) return 0;
  if (maximum !== undefined && (n<0 || n>maximum)) throw outOfRange(name,n,">= 0 && <= "+maximum);
  if (n<0) throw outOfRange(name,n,">= 0");
  return n;
}

function copy(this: Uint8Array, target:unknown, targetStart?:number, sourceStart?:number, sourceEnd?:number) {
  if (!ArrayBuffer.isView(this)) throw invalidArgType("source",this);
  if (!ArrayBuffer.isView(target)) throw invalidArgType("target",target);
  const sourceBytes = bytesOf(this);
  const destBytes = bytesOf(target);
  const tStart = copyOffset(targetStart ?? 0,"targetStart");
  const sStart = copyOffset(sourceStart ?? 0,"sourceStart",sourceBytes.length);
  const sEnd = Math.min(copyOffset(sourceEnd===undefined?sourceBytes.length:sourceEnd,"sourceEnd"),sourceBytes.length);
  const targetLength = destBytes.length;
  if (tStart >= targetLength || sStart >= sEnd) return 0;
  const count = Math.min(sEnd - sStart, targetLength - tStart);
  const segment = sourceBytes.subarray(sStart, sStart + count);
  destBytes.set(segment, tStart);
  return count;
}

export function installBufferCompare(Buffer: typeof import("node:buffer").Buffer) {
  for (const [name,fn] of [["compare",staticCompare],["compare",compare],["equals",equals],["copy",copy]] as const) {
    Object.defineProperty(fn,"name",{value:name,configurable:true});
  }
  Object.assign(Buffer,{compare:staticCompare});
  Object.assign(Buffer.prototype,{compare,equals,copy});
}
