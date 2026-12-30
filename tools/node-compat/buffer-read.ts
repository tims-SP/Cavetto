// Spec: docs/specs/node-compat.md
// Node validates Buffer read offsets explicitly. buffer@6 coerces them with
// >>> 0 and reports its own RangeError messages.
import {received} from "./argument-errors.ts";

type Reader = (this: Uint8Array, ...args: unknown[]) => unknown;
type ReadName =
  | "readUInt8" | "readUInt16LE" | "readUInt16BE" | "readUInt32LE" | "readUInt32BE"
  | "readUIntLE" | "readUIntBE"
  | "readInt8" | "readInt16LE" | "readInt16BE" | "readInt32LE" | "readInt32BE"
  | "readIntLE" | "readIntBE"
  | "readFloatLE" | "readFloatBE" | "readDoubleLE" | "readDoubleBE"
  | "readBigUInt64LE" | "readBigUInt64BE" | "readBigInt64LE" | "readBigInt64BE";

type Kind = "full" | "ieee" | "big";

const variable = new Set<ReadName>(["readUIntLE", "readUIntBE", "readIntLE", "readIntBE"]);
const aliases: ReadonlyArray<readonly [string, ReadName]> = [
  ["readUintLE", "readUIntLE"], ["readUintBE", "readUIntBE"],
  ["readUint8", "readUInt8"], ["readUint16LE", "readUInt16LE"], ["readUint16BE", "readUInt16BE"],
  ["readUint32LE", "readUInt32LE"], ["readUint32BE", "readUInt32BE"],
  ["readBigUint64LE", "readBigUInt64LE"], ["readBigUint64BE", "readBigUInt64BE"],
];

const definitions: ReadonlyArray<readonly [ReadName, number | null, Kind]> = [
  ["readUIntLE", null, "full"], ["readUIntBE", null, "full"],
  ["readIntLE", null, "full"], ["readIntBE", null, "full"],
  ["readUInt8", 1, "full"], ["readUInt16LE", 2, "full"], ["readUInt16BE", 2, "full"],
  ["readUInt32LE", 4, "full"], ["readUInt32BE", 4, "full"],
  ["readInt8", 1, "full"], ["readInt16LE", 2, "full"], ["readInt16BE", 2, "full"],
  ["readInt32LE", 4, "full"], ["readInt32BE", 4, "full"],
  ["readFloatLE", 4, "ieee"], ["readFloatBE", 4, "ieee"],
  ["readDoubleLE", 8, "ieee"], ["readDoubleBE", 8, "ieee"],
  ["readBigUInt64LE", 8, "big"], ["readBigUInt64BE", 8, "big"],
  ["readBigInt64LE", 8, "big"], ["readBigInt64BE", 8, "big"],
];

export function invalidArgType(name: string, value: unknown): TypeError {
  return Object.assign(
    new TypeError(`The "${name}" argument must be of type number. Received ${received(value)}`),
    {code: "ERR_INVALID_ARG_TYPE"}
  );
}

export function separators(text: string): string {
  const start = text.startsWith("-") ? 1 : 0;
  let result = "";
  let i = text.length;
  for (; i >= start + 4; i -= 3) result = "_" + text.slice(i - 3, i) + result;
  return text.slice(0, i) + result;
}

function format(value: number): string {
  return Number.isInteger(value) && Math.abs(value) > 2 ** 32 ? separators(String(value)) : String(value);
}

export function outOfRange(name: string, range: string, value: number): RangeError {
  return Object.assign(
    new RangeError(`The value of "${name}" is out of range. It must be ${range}. Received ${format(value)}`),
    {code: "ERR_OUT_OF_RANGE"}
  );
}

function outOfBounds(): RangeError {
  return Object.assign(
    new RangeError("Attempt to access memory outside buffer bounds"),
    {code: "ERR_BUFFER_OUT_OF_BOUNDS"}
  );
}

function numberArg(name: string, value: unknown): number {
  if (typeof value !== "number") throw invalidArgType(name, value);
  return value;
}

function isFractional(value: number): boolean {
  return Number.isNaN(value) || Number.isFinite(value) && !Number.isInteger(value);
}

function integerArg(name: string, value: unknown): number {
  const number = numberArg(name, value);
  if (isFractional(number)) throw outOfRange(name, "an integer", number);
  return number;
}

export function offsetArg(value: unknown, byteLength: number, length: number): number {
  const offset = value === undefined ? 0 : integerArg("offset", value);
  const max = length - byteLength;
  if (max < 0) throw outOfBounds();
  if (offset < 0 || offset > max) throw outOfRange("offset", `>= 0 and <= ${max}`, offset);
  return offset;
}

export function byteLengthArg(value: unknown): number {
  if (typeof value === "bigint") {
    throw new TypeError("Cannot convert a BigInt value to a number");
  }
  if (typeof value === "symbol") {
    throw new TypeError("Cannot convert a Symbol value to a number");
  }
  const byteLength = integerArg("byteLength", value);
  if (byteLength < 1 || byteLength > 6) throw outOfRange("byteLength", ">= 1 and <= 6", byteLength);
  return byteLength;
}

function variableOffset(value: unknown, byteLength: number, length: number): number {
  const offset = value === undefined ? 0 : integerArg("offset", value);
  const max = length - byteLength;
  if (max < 0) {
    if (offset < 0 || offset > length) throw outOfRange("offset", `>= 0 and <= ${length}`, offset);
    throw outOfBounds();
  }
  if (offset < 0 || offset > max) throw outOfRange("offset", `>= 0 and <= ${max}`, offset);
  return offset;
}

const typedArrayPrototype = Object.getPrototypeOf(Uint8Array.prototype);
const typedArrayTag = Object.getOwnPropertyDescriptor(typedArrayPrototype, Symbol.toStringTag)!.get!;
const typedArrayBuffer = Object.getOwnPropertyDescriptor(typedArrayPrototype, "buffer")!.get!;
const typedArrayByteOffset = Object.getOwnPropertyDescriptor(typedArrayPrototype, "byteOffset")!.get!;
const typedArrayByteLength = Object.getOwnPropertyDescriptor(typedArrayPrototype, "byteLength")!.get!;

export function isByteArray(value: unknown): value is Uint8Array {
  return ArrayBuffer.isView(value) && typedArrayTag.call(value) === "Uint8Array";
}

const dataViewBuffer = Object.getOwnPropertyDescriptor(DataView.prototype, "buffer")!.get!;
const dataViewByteOffset = Object.getOwnPropertyDescriptor(DataView.prototype, "byteOffset")!.get!;
const dataViewByteLength = Object.getOwnPropertyDescriptor(DataView.prototype, "byteLength")!.get!;

// Native byte operations see the view's slots, even when own properties
// shadow the backing store or move its apparent offset outside a subview.
export function rawBytes(value: ArrayBufferView): Uint8Array {
  if (typedArrayTag.call(value) === undefined) {
    return new Uint8Array(dataViewBuffer.call(value), dataViewByteOffset.call(value), dataViewByteLength.call(value));
  }
  const buffer: ArrayBufferLike = typedArrayBuffer.call(value);
  const byteOffset: number = typedArrayByteOffset.call(value);
  const byteLength: number = typedArrayByteLength.call(value);
  if (byteLength === 0) return new Uint8Array(0);
  return new Uint8Array(buffer, byteOffset, byteLength);
}

function bytesOf(value: unknown): Uint8Array {
  if (ArrayBuffer.isView(value)) return rawBytes(value);
  if (value instanceof Uint8Array) throw invalidArgType("this", value);
  return new Uint8Array(0);
}

function readInteger(bytes: Uint8Array, offset: number, byteLength: number, little: boolean, signed: boolean): number {
  let value = 0;
  for (let i = 0; i < byteLength; i++) {
    const byte = bytes[offset + (little ? i : byteLength - 1 - i)]!;
    value += byte * 2 ** (8 * i);
  }
  if (signed) {
    const limit = 2 ** (8 * byteLength);
    if (value >= limit / 2) value -= limit;
  }
  return value;
}

function ieee(bytes: Uint8Array, offset: number, little: boolean, size: number): number {
  const view = new DataView(bytes.buffer, bytes.byteOffset + offset, size);
  return size === 4 ? view.getFloat32(0, little) : view.getFloat64(0, little);
}

function big(bytes: Uint8Array, offset: number, little: boolean, signed: boolean): bigint {
  const view = new DataView(bytes.buffer, bytes.byteOffset + offset, 8);
  return signed ? view.getBigInt64(0, little) : view.getBigUint64(0, little);
}

function functionName(name: ReadName): string {
  if (name === "readFloatLE") return "readFloatForwards";
  if (name === "readFloatBE") return "readFloatBackwards";
  if (name === "readDoubleLE") return "readDoubleForwards";
  if (name === "readDoubleBE") return "readDoubleBackwards";
  if (variable.has(name) || name.startsWith("readBig")) return name;
  return "";
}

function reader(name: ReadName, byteLength: number | null, kind: Kind): Reader {
  const little = name.endsWith("LE");
  const signed = /^read(?:Int|BigInt)/.test(name);
  if (byteLength === null) {
    return function variableRead(this: Uint8Array, ...args: unknown[]): number {
      const offset = args[0], length = args[1];
      const bytes = bytesOf(this);
      if (offset === undefined) throw invalidArgType("offset", offset);
      if (length === undefined) throw invalidArgType("byteLength", length);
      const size = byteLengthArg(length);
      const start = variableOffset(offset, size, bytes.length);
      return readInteger(bytes, start, size, little, signed);
    };
  }
  if (kind === "big") {
    return function bigRead(this: Uint8Array, offset?: unknown): bigint {
      const bytes = bytesOf(this);
      const start = offsetArg(offset, byteLength, bytes.length);
      return big(bytes, start, little, signed);
    };
  }
  if (kind === "ieee") {
    return function floatRead(this: Uint8Array, offset?: unknown): number {
      const bytes = bytesOf(this);
      const start = offsetArg(offset, byteLength, bytes.length);
      return ieee(bytes, start, little, byteLength);
    };
  }
  return function intRead(this: Uint8Array, offset?: unknown): number {
    const bytes = bytesOf(this);
    const start = offsetArg(offset, byteLength, bytes.length);
    return readInteger(bytes, start, byteLength, little, signed);
  };
}

function arity(name: ReadName): number {
  if (variable.has(name)) return 2;
  if (name.startsWith("readFloat") || name.startsWith("readDouble") || name.startsWith("readBig")) return 0;
  return 1;
}

export function installBufferRead(Buffer: typeof import("node:buffer").Buffer) {
  const proto = Buffer.prototype as unknown as Record<string, unknown>;
  const installed = new Map<string, Reader>();
  for (const [name, byteLength, kind] of definitions) {
    const method = reader(name, byteLength, kind);
    Object.defineProperties(method, {
      name: {value: functionName(name), configurable: true},
      length: {value: arity(name), configurable: true},
    });
    installed.set(name, method);
    Object.defineProperty(proto, name, {value: method, writable: true, enumerable: true, configurable: true});
  }
  for (const [alias, target] of aliases) {
    Object.defineProperty(proto, alias, {
      value: installed.get(target), writable: true, enumerable: true, configurable: true,
    });
  }
}
