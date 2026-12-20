// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {received} from "./argument-errors";

export function numeric(name: string, value: unknown, min: number, max: number, option = true) {
  const path = option ? "options." + name : name;
  const kind = option ? "property" : "argument";
  if (typeof value !== "number") {
    throw Object.assign(TypeError('The "' + path + '" ' + kind + ' must be of type number. Received ' + received(value)),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
  if (!Number.isFinite(value) || value < min || value > max) {
    const range = !Number.isFinite(value) ? "a finite number" :
      ">= " + min + (max === Infinity ? "" : " and <= " + max);
    throw Object.assign(RangeError('The value of "' + path + '" is out of range. It must be ' + range + '. Received ' + value),
      {code: "ERR_OUT_OF_RANGE"});
  }
  return value;
}

export function dictionary(value: unknown) {
  if (value === undefined) return;
  if (ArrayBuffer.isView(value)) return Buffer.from(value.buffer, value.byteOffset, value.byteLength);
  if (value instanceof ArrayBuffer) return Buffer.from(value);
  throw Object.assign(TypeError('The "options.dictionary" property must be an instance of Buffer, TypedArray, DataView, or ArrayBuffer. Received ' + received(value)),
    {code: "ERR_INVALID_ARG_TYPE"});
}

export function deflateOptions(options: Record<string, unknown> = {}) {
  const ranges = {chunkSize: [64, Infinity], windowBits: [8, 15], level: [-1, 9], memLevel: [1, 9], strategy: [0, 4]} as const;
  for (const [name, [min, max]] of Object.entries(ranges)) {
    const value = options[name];
    if (value !== undefined && !Number.isNaN(value)) numeric(name, value, min, max);
  }
  const dict = dictionary(options.dictionary);
  if (dict) return {...options, dictionary: dict};
  return options;
}
