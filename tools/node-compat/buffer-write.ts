// Spec: docs/specs/node-compat.md
import {invalidArgType, offsetArg, byteLengthArg, outOfRange, separators} from "./buffer-read.ts";

type Writer = (this: Uint8Array, ...args: unknown[]) => unknown;
type WriteName =
  | "writeUInt8" | "writeUInt16LE" | "writeUInt16BE" | "writeUInt32LE" | "writeUInt32BE"
  | "writeUIntLE" | "writeUIntBE"
  | "writeInt8" | "writeInt16LE" | "writeInt16BE" | "writeInt32LE" | "writeInt32BE"
  | "writeIntLE" | "writeIntBE"
  | "writeFloatLE" | "writeFloatBE" | "writeDoubleLE" | "writeDoubleBE"
  | "writeBigUInt64LE" | "writeBigUInt64BE" | "writeBigInt64LE" | "writeBigInt64BE";
type Kind = "uint" | "int" | "ieee" | "big";

const variable = new Set<WriteName>(["writeUIntLE", "writeUIntBE", "writeIntLE", "writeIntBE"]);
const aliases: ReadonlyArray<readonly [string, WriteName]> = [
  ["writeUintLE", "writeUIntLE"], ["writeUintBE", "writeUIntBE"],
  ["writeUint8", "writeUInt8"], ["writeUint16LE", "writeUInt16LE"], ["writeUint16BE", "writeUInt16BE"],
  ["writeUint32LE", "writeUInt32LE"], ["writeUint32BE", "writeUInt32BE"],
  ["writeBigUint64LE", "writeBigUInt64LE"], ["writeBigUint64BE", "writeBigUInt64BE"],
];
const definitions: ReadonlyArray<readonly [WriteName, number | null, Kind]> = [
  ["writeUIntLE", null, "uint"], ["writeUIntBE", null, "uint"],
  ["writeIntLE", null, "int"], ["writeIntBE", null, "int"],
  ["writeUInt8", 1, "uint"], ["writeUInt16LE", 2, "uint"], ["writeUInt16BE", 2, "uint"],
  ["writeUInt32LE", 4, "uint"], ["writeUInt32BE", 4, "uint"],
  ["writeInt8", 1, "int"], ["writeInt16LE", 2, "int"], ["writeInt16BE", 2, "int"],
  ["writeInt32LE", 4, "int"], ["writeInt32BE", 4, "int"],
  ["writeFloatLE", 4, "ieee"], ["writeFloatBE", 4, "ieee"],
  ["writeDoubleLE", 8, "ieee"], ["writeDoubleBE", 8, "ieee"],
  ["writeBigUInt64LE", 8, "big"], ["writeBigUInt64BE", 8, "big"],
  ["writeBigInt64LE", 8, "big"], ["writeBigInt64BE", 8, "big"],
];

function bigFormat(value: bigint): string {
  const text = value.toString();
  return value > 4294967296n || value < -4294967296n ? separators(text) + "n" : text + "n";
}

function bigRange(range: string, value: bigint): RangeError {
  return Object.assign(
    new RangeError(`The value of "value" is out of range. It must be ${range}. Received ${bigFormat(value)}`),
    {code: "ERR_OUT_OF_RANGE"}
  );
}

function toNumber(value: unknown): number {
  if (typeof value === "bigint" || typeof value === "symbol") {
    throw new TypeError(`Cannot convert a ${typeof value === "bigint" ? "BigInt" : "Symbol"} value to a number`);
  }
  return + (value as number);
}

function checkInt(value: number, min: number, max: number, byteLength: number): void {
  if (value > max || value < min) {
    const range = byteLength > 3
      ? (min === 0
        ? `>= 0 and < 2 ** ${(byteLength + 1) * 8}`
        : `>= -(2 ** ${(byteLength + 1) * 8 - 1}) and < 2 ** ${(byteLength + 1) * 8 - 1}`)
      : `>= ${min} and <= ${max}`;
    throw outOfRange("value", range, value);
  }
}

function checkBig(value: bigint, min: bigint, max: bigint, signed: boolean): void {
  if (value > max || value < min) {
    const range = signed ? ">= -(2n ** 63n) and < 2n ** 63n" : ">= 0n and < 2n ** 64n";
    if (typeof value === "number") throw outOfRange("value", range, value);
    throw bigRange(range, value);
  }
}

function writeInteger(bytes: Uint8Array, offset: number, byteLength: number, little: boolean, value: number): void {
  value = Math.trunc(value);
  let magnitude = value < 0 ? value + 2 ** (8 * byteLength) : value;
  for (let i = 0; i < byteLength; i++) {
    const index = offset + (little ? i : byteLength - 1 - i);
    bytes[index] = magnitude % 256;
    magnitude = Math.floor(magnitude / 256);
  }
}

function writeIeee(bytes: Uint8Array, offset: number, little: boolean, size: number, value: number): void {
  const view = new DataView(bytes.buffer, bytes.byteOffset + offset, size);
  if (size === 4) view.setFloat32(0, value, little);
  else view.setFloat64(0, value, little);
}

function writeBigInt(bytes: Uint8Array, offset: number, little: boolean, value: bigint): void {
  const view = new DataView(bytes.buffer, bytes.byteOffset + offset, 8);
  view.setBigInt64(0, value, little);
}

function writer(name: WriteName, byteLength: number | null, kind: Kind): Writer {
  const little = name.endsWith("LE");
  const signed = kind === "int" || name.startsWith("writeInt");
  if (kind === "big") {
    const isSigned = name.startsWith("writeBigInt");
    return function bigWrite(this: Uint8Array, ...args: unknown[]): number {
      const value = args[0] as bigint, offset = args[1];
      checkBig(value, isSigned ? -0x8000000000000000n : 0n, isSigned ? 0x7fffffffffffffffn : 0xffffffffffffffffn, isSigned);
      const start = offsetArg(offset, 8, this.length);
      // Range and offset validation precede conversion, including for boxed BigInts.
      let bits: bigint;
      try { bits = value & 0xffffffffffffffffn; }
      catch (error) {
        if (typeof value === "object" && value !== null || typeof value === "function") throw error;
        throw new TypeError("Cannot mix BigInt and other types, use explicit conversions");
      }
      writeBigInt(this, start, little, bits);
      return start + 8;
    };
  }
  if (byteLength === null) {
    return function variableWrite(this: Uint8Array, ...args: unknown[]): number {
      const offset = args[1];
      const size = byteLengthArg(args[2]);
      if (offset === undefined) throw invalidArgType("offset", offset);
      const value = toNumber(args[0]);
      const min = signed ? -(2 ** (size * 8 - 1)) : 0;
      const max = signed ? 2 ** (size * 8 - 1) - 1 : 2 ** (size * 8) - 1;
      checkInt(value, min, max, size - 1);
      const start = offsetArg(offset, size, this.length);
      writeInteger(this, start, size, little, value);
      return start + size;
    };
  }
  if (kind === "ieee") {
    return function floatWrite(this: Uint8Array, ...args: unknown[]): number {
      const value = toNumber(args[0]), offset = args[1];
      const start = offsetArg(offset, byteLength, this.length);
      writeIeee(this, start, little, byteLength, value);
      return start + byteLength;
    };
  }
  const min = signed ? -(2 ** (byteLength * 8 - 1)) : 0;
  const max = signed ? 2 ** (byteLength * 8 - 1) - 1 : 2 ** (byteLength * 8) - 1;
  return function intWrite(this: Uint8Array, ...args: unknown[]): number {
    const value = toNumber(args[0]), offset = args[1];
    if (byteLength === 1 && offset !== undefined && typeof offset !== "number") throw invalidArgType("offset", offset);
    checkInt(value, min, max, byteLength - 1);
    const start = offsetArg(offset, byteLength, this.length);
    if (byteLength === 1) {
      this[start] = value;
      return start + 1;
    }
    writeInteger(this, start, byteLength, little, value);
    return start + byteLength;
  };
}

function canonical(name: WriteName): string {
  switch (name) {
    case "writeFloatLE": return "writeFloatForwards";
    case "writeFloatBE": return "writeFloatBackwards";
    case "writeDoubleLE": return "writeDoubleForwards";
    case "writeDoubleBE": return "writeDoubleBackwards";
    default: return name;
  }
}

function arity(name: WriteName): number {
  return variable.has(name) ? 3 : 1;
}

export function installBufferWrite(Buffer: typeof import("node:buffer").Buffer) {
  const proto = Buffer.prototype as unknown as Record<string, unknown>;
  const installed = new Map<string, Writer>();
  for (const [name, byteLength, kind] of definitions) {
    const method = writer(name, byteLength, kind);
    Object.defineProperties(method, {
      name: {value: canonical(name), configurable: true},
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
