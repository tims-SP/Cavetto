// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";

export function statfsCounters(input: Record<string,string>, options?: {bigint?: boolean}) {
  return Object.fromEntries(Object.entries(input).map(([name,count]) =>
    [name,options?.bigint ? BigInt(count) : Number(count)]));
}

export function numberInRange(value: unknown, label: string, max: number, min=0) {
  if (typeof value !== "number") {
    throw Object.assign(new TypeError(`The "${label}" argument must be of type number. Received ${received(value)}`),
      {code:"ERR_INVALID_ARG_TYPE"});
  }
  if (!Number.isInteger(value) || value < min || value > max) {
    const constraint = Number.isInteger(value) ? ">= "+min+" && <= "+max : "an integer";
    throw Object.assign(new RangeError(`The value of "${label}" is out of range. It must be ${constraint}. Received ${value}`),
      {code:"ERR_OUT_OF_RANGE"});
  }
  return value;
}
export function ownership(uid:unknown,gid:unknown) {
  return [numberInRange(uid,"uid",0xffffffff,-1),numberInRange(gid,"gid",0xffffffff,-1)];
}
export function descriptor(fd: unknown) { return numberInRange(fd,"fd",0x7fffffff); }
export function permissions(mode: unknown) {
  if (typeof mode === "string") {
    if (!/^[0-7]+$/.test(mode)) throw Object.assign(new TypeError("Invalid mode"),{code:"ERR_INVALID_ARG_VALUE"});
    mode = parseInt(mode,8);
  }
  return numberInRange(mode,"mode",0xffffffff) & 0o777;
}
export function lengthOption(value: unknown=0) {
  return Math.max(0,numberInRange(value,"len",Number.MAX_SAFE_INTEGER,Number.MIN_SAFE_INTEGER));
}

const dateTime = Date.prototype.getTime;
export function timestamp(value: unknown) {
  // The Date intrinsic reads the internal slot even across realms. A
  // shadowing getTime method cannot change either the value or its type.
  if (typeof value === "object" && value !== null) {
    let millis: number;
    try { millis = Reflect.apply(dateTime,value,[]); }
    catch { millis = NaN; }
    if (Number.isFinite(millis)) return millis/1000;
  }
  if (typeof value === "string" && Number.isFinite(Number(value))) return Number(value);
  if (typeof value === "number" && Number.isFinite(value)) return value < 0 ? Date.now()/1000 : value;
  throw Object.assign(new TypeError("Expected timestamp, numeric string or Date"),{code:"ERR_INVALID_ARG_TYPE"});
}

// This mask only affects files created by this application realm.
let mask = 0o077;
export function umask(next?: number | string) {
  const old = mask;
  if (next !== undefined) mask = permissions(next);
  return old;
}
export function creationMode(mode: unknown, fallback: number) {
  return (mode === undefined ? fallback : permissions(mode)) & ~mask;
}
