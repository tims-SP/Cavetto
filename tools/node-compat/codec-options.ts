// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {received} from "./argument-errors";
import {rawBytes} from "./buffer-read.ts";

const operationLimit = 8 * 1024 * 1024;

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

export function codecOutputLimit(value: unknown) {
  if (value === undefined || Number.isNaN(value)) return operationLimit;
  const max = numeric("maxOutputLength", value, 1, Number.MAX_SAFE_INTEGER);
  // Node compares whole bytes against the supplied number. Both providers
  // require an integer budget and must stay within the per-operation cap.
  return Math.min(Math.floor(max), operationLimit);
}

function viewBuffer(value: ArrayBufferView) {
  const bytes = rawBytes(value);
  return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

export function codecBytes(value: unknown, reserved = 0) {
  const sizeError = () => Object.assign(RangeError("codec input budget"), {code: "EFBIG"});
  if (typeof value === "string") {
    if (Buffer.byteLength(value) > operationLimit - reserved) throw sizeError();
    return Buffer.from(value);
  }
  if (!ArrayBuffer.isView(value) && !(value instanceof ArrayBuffer)) {
    throw Object.assign(TypeError("invalid compression input"), {code: "ERR_INVALID_ARG_TYPE"});
  }
  const bytes = ArrayBuffer.isView(value) ? viewBuffer(value) : Buffer.from(value);
  if (bytes.length > operationLimit - reserved) throw sizeError();
  return bytes;
}

export function dictionary(value: unknown) {
  if (value === undefined) return;
  if (!ArrayBuffer.isView(value) && !(value instanceof ArrayBuffer)) {
    throw Object.assign(TypeError('The "options.dictionary" property must be an instance of Buffer, TypedArray, DataView, or ArrayBuffer. Received ' + received(value)),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
  // A decoder can need this data on a later write or reset. Keep the
  // requested byte range independent of subsequent changes by the caller.
  const bytes = ArrayBuffer.isView(value) ? viewBuffer(value) : Buffer.from(value);
  if (bytes.length > operationLimit) throw Object.assign(RangeError("dictionary budget"), {code: "EFBIG"});
  return Buffer.from(bytes);
}

export function rejectGarbageAfterEnd(value: unknown) {
  if (value !== undefined && typeof value !== "boolean") {
    throw Object.assign(TypeError('The "options.rejectGarbageAfterEnd" property must be of type boolean. Received ' + received(value)),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
  return value === true;
}

export function deflateOptions(method: string, input: Record<string, unknown>) {
  const options = {...input};
  const header = method === "inflate" || method === "gunzip" || method === "unzip";
  const ranges = {
    chunkSize: [64, Infinity], windowBits: [method === "gzip" ? 9 : 8, 15],
    level: [-1, 9], memLevel: [1, 9], strategy: [0, 4], flush: [0, 5], finishFlush: [0, 5],
  } as const;
  for (const [name, [min, max]] of Object.entries(ranges)) {
    const value = options[name];
    if (value === undefined) continue;
    if (Number.isNaN(value) || (header && name === "windowBits" && (value === null || value === 0))) {
      delete options[name];
      continue;
    }
    numeric(name, value, min, max);
  }
  if (method === "deflateRaw" && options.windowBits === 8) options.windowBits = 9;
  const dict = dictionary(options.dictionary);
  if (dict) options.dictionary = dict;
  rejectGarbageAfterEnd(options.rejectGarbageAfterEnd);
  // zlib consumes and emits bytes even when passed generic stream options.
  if (options.encoding || options.objectMode || options.writableObjectMode || options.decodeStrings === false) {
    Object.assign(options, {encoding: null, objectMode: false, writableObjectMode: false, decodeStrings: true});
  }
  return options;
}

export function validateCodecCallback(callback: unknown) {
  if (typeof callback !== "function") {
    throw Object.assign(TypeError('The "callback" argument must be of type function. Received ' + received(callback)),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
}

// Both the native bridge and the portable budget guard report this code.
// Preserve codec-specific failures such as zlib's Z_DATA_ERROR.
export function outputError(error: unknown, max: number) {
  if (error && typeof error === "object" && "code" in error && error.code === "ERR_BUFFER_TOO_LARGE") {
    return Object.assign(RangeError("Cannot create a Buffer larger than " + max + " bytes"), {code: error.code});
  }
  return error;
}
