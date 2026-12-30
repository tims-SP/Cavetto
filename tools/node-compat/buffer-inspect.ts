// Spec: docs/specs/node-compat.md
import {deprecate} from "./util-functions.ts";
import {received} from "./argument-errors.ts";
import {rawBytes} from "./buffer-read.ts";

type InspectOptions = {
  showHidden?: boolean;
  depth?: number | null;
  colors?: boolean;
  breakLength?: number;
  compact?: boolean | number;
  customInspect?: boolean;
  sorted?: boolean | ((a: string, b: string) => number);
  maxArrayLength?: number | null;
  maxStringLength?: number | null;
  numericSeparator?: boolean;
  getters?: boolean | "get" | "set";
  stylize?: (str: string, styleType?: string) => string;
};

type InspectFn = (value: unknown, options?: InspectOptions) => string;

type BufferModule = {
  Buffer: {prototype: Record<PropertyKey, unknown>; alloc: (size: number) => unknown};
  SlowBuffer?: unknown;
  INSPECT_MAX_BYTES?: number;
  kMaxLength: number;
};

const CUSTOM_INSPECT = Symbol.for("nodejs.util.inspect.custom");
const typedProto = Object.getPrototypeOf(Uint8Array.prototype);
const typedLength = Object.getOwnPropertyDescriptor(typedProto, "length")!.get!;

function runtimeInspect(): InspectFn | undefined {
  const util = process.getBuiltinModule?.("util");
  if (util && typeof util.inspect === "function") return util.inspect as InspectFn;
  return undefined;
}

function invalidType(name: string, type: string, value: unknown): TypeError {
  return Object.assign(new TypeError(
    'The "' + name + '" argument must be of type ' + type + '. Received ' + received(value)),
    {code: "ERR_INVALID_ARG_TYPE"});
}

function rangeError(value: unknown, range: string, receivedText?: string): RangeError {
  return Object.assign(new RangeError(
    'The value of "size" is out of range. It must be ' + range + '. Received ' + (receivedText ?? received(value))),
    {code: "ERR_OUT_OF_RANGE"});
}
function receivedNumber(value: number): string {
  const text = String(value);
  if (!Number.isFinite(value)) return text;
  const [intPart = "", frac] = text.split(".");
  const grouped = intPart.replace(/\B(?=(\d{3})+(?!\d))/g, "_");
  return frac === undefined ? grouped : grouped + "." + frac;
}

function inspectMaxValue(value: unknown): number {
  if (typeof value !== "number") throw invalidType("INSPECT_MAX_BYTES", "number", value);
  if (value < 0 || Number.isNaN(value)) {
    throw Object.assign(new RangeError(
      'The value of "INSPECT_MAX_BYTES" is out of range. It must be >= 0. Received ' + receivedNumber(value)),
      {code: "ERR_OUT_OF_RANGE"});
  }
  return value;
}

function constructorName(self: object): string {
  try {
    const ctor = (self as {constructor?: unknown}).constructor;
    const name = typeof ctor === "function" && Object.hasOwn(ctor, "name") ? Reflect.get(ctor, "name") : undefined;
    return typeof name === "string" ? name : "Buffer";
  } catch { /* default */ }
  return "Buffer";
}

function isIndexKey(key: PropertyKey, length: number): boolean {
  return typeof key === "string" && /^(0|[1-9]\d*)$/.test(key) && Number(key) < length;
}

const active = new WeakSet<object>();
function inspectBody(self: ArrayBufferView, length: number, ctx?: InspectOptions): string {
  const max = mod!.INSPECT_MAX_BYTES as number;
  const count = Math.trunc(Math.min(max,length));
  const bytes = rawBytes(self);
  let hex = "";
  for (let i = 0; i < count; i++) {
    if (i > 0) hex += " ";
    hex += bytes[i]!.toString(16).padStart(2, "0");
  }
  const remaining = length - max;
  if (remaining > 0) hex += " ... " + remaining + " more byte" + (remaining > 1 ? "s" : "");
  if (ctx) {
    const hidden = ctx.showHidden === true;
    // Capture all own fields before nested custom inspectors can delete
    // or replace later fields. Keep getters lazy under the host policy.
    const fields: [string | symbol, PropertyDescriptor][] = [];
    for (const key of Reflect.ownKeys(self)) {
      if (isIndexKey(key, length)) continue;
      const d = Object.getOwnPropertyDescriptor(self, key);
      if (!d || (!hidden && !d.enumerable)) continue;
      fields.push([key,d]);
    }
    if (fields.length > 0) {
      if (length !== 0) hex += ", ";
      const inspect = runtimeInspect();
      if (inspect) {
        const pieces: string[] = [];
        for (const [key,d] of fields) {
          let valueText: string;
          if (typeof d.get === "function" && !("value" in d)) {
            valueText = "[Getter]";
          } else {
            valueText = inspect(d.value, {...ctx, breakLength: Infinity, compact: true});
          }
          const keyText = typeof key === "symbol"
            ? "[" + inspect(key, {breakLength: Infinity, compact: true}) + "]"
            : (isValidIdentifier(key) ? key : inspect(key, {breakLength: Infinity, compact: true}));
          pieces.push(keyText + ": " + valueText);
        }
        if (ctx.sorted) pieces.sort(typeof ctx.sorted === "function" ? ctx.sorted : undefined);
        hex += pieces.join(", ");
      }
    }
  }
  return "<" + constructorName(self) + " " + hex + ">";
}

function isValidIdentifier(key: string): boolean {
  return /^[A-Za-z_$][A-Za-z0-9_$]*$/.test(key);
}

function prototypeInspect(this: unknown, _depth?: number, ctx?: InspectOptions): string {
  if (this == null) throw new TypeError("Cannot read properties of " + this + " (reading 'length')");
  if (!ArrayBuffer.isView(this)) {
    if (this === mod!.Buffer.prototype) throw new TypeError("Method get TypedArray.prototype.length called on incompatible receiver [object Object]");
    throw Object.assign(new TypeError("argument must be a buffer"),{code:"ERR_INVALID_ARG_TYPE"});
  }
  if (active.has(this)) return "[Circular]";
  active.add(this);
  try {
    const length = this instanceof DataView ? 0 : typedLength.call(this);
    return inspectBody(this, length, ctx);
  } finally {
    active.delete(this);
  }
}

let mod: BufferModule | undefined;

function SlowBuffer(size: unknown): unknown {
  if (typeof size !== "number") throw invalidType("size", "number", size);
  if (!(size >= 0 && size <= mod!.kMaxLength)) {
    throw rangeError(size, ">= 0 && <= " + mod!.kMaxLength, receivedNumber(size));
  }
  return mod!.Buffer.alloc(size);
}

export function installBufferInspect(bufferModule: BufferModule) {
  mod = bufferModule;
  const proto = bufferModule.Buffer.prototype;
  Object.defineProperty(prototypeInspect, "name", {value:"inspect", configurable:true});
  let maxBytes = typeof bufferModule.INSPECT_MAX_BYTES === "number" ? bufferModule.INSPECT_MAX_BYTES : 50;
  Object.defineProperty(bufferModule, "INSPECT_MAX_BYTES", {
    get() { return maxBytes; },
    set(value: unknown) { maxBytes = inspectMaxValue(value); },
    enumerable: true,
    configurable: true,
  });
  Object.defineProperty(proto, "inspect", {
    value: prototypeInspect, writable: true, enumerable: true, configurable: true,
  });
  Object.defineProperty(proto, CUSTOM_INSPECT, {
    value: prototypeInspect, writable: true, enumerable: true, configurable: true,
  });
  const slow = deprecate(SlowBuffer,"SlowBuffer() is deprecated. Please use Buffer.allocUnsafeSlow()", "DEP0030");
  Object.defineProperty(bufferModule, "SlowBuffer", {
    value: slow, writable: true, enumerable: true, configurable: true,
  });
}
