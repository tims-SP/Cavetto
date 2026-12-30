// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";
import {isByteArray} from "./buffer-read.ts";
import {typedBytes} from "./byte-view.ts";

function invalidArgType(name: string, value: unknown): TypeError {
  return Object.assign(
    new TypeError(`The "${name}" argument must be an instance of Buffer or Uint8Array. Received ${received(value)}`),
    {code: "ERR_INVALID_ARG_TYPE"}
  );
}

function invalidListType(value: unknown): TypeError {
  return Object.assign(
    new TypeError(`The "list" argument must be an instance of Array. Received ${received(value)}`),
    {code: "ERR_INVALID_ARG_TYPE"}
  );
}

function invalidLength(value: unknown): TypeError {
  return Object.assign(
    new TypeError(`The "length" argument must be of type number. Received ${received(value)}`),
    {code: "ERR_INVALID_ARG_TYPE"}
  );
}

function outOfRange(value: number, message: string): RangeError {
  return Object.assign(
    new RangeError(`The value of "length" is out of range. It must be ${message}. Received ${value}`),
    {code: "ERR_OUT_OF_RANGE"}
  );
}

// Read intrinsic bounds even if the input shadows .length or .byteLength.
const byteLength = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype),"byteLength")!.get!;

export function installBufferConcat(Buffer: typeof import("node:buffer").Buffer, maxLength: number) {
  function concat(this: typeof Buffer, list: unknown, length?: unknown): import("node:buffer").Buffer {
    if (!Array.isArray(list)) throw invalidListType(list);

    if (!list.length) return Buffer.alloc(0);
    if (length !== undefined) {
      if (typeof length !== "number") throw invalidLength(length);
      if (!Number.isInteger(length)) throw outOfRange(length, "an integer");
      if (length < 0 || length > maxLength) throw outOfRange(length, `>= 0 && <= ${maxLength}`);
    }
    const views: Uint8Array[] = [];
    let total = 0;
    for (let i = 0; i < list.length; i++) {
      const item: unknown = list[i];
      if (!isByteArray(item)) throw invalidArgType(`list[${i}]`, item);
      views.push(item);
      total += byteLength.call(item);
    }
    const size = length ?? total;
    const out = Buffer.alloc(size);
    let offset = 0;
    for (const view of views) {
      if (offset === size) break;
      const n = byteLength.call(view);
      const available = Math.min(n, size - offset);
      out.set(n > available ? typedBytes(view).subarray(0, available) : view, offset);
      offset += available;
    }
    return out;
  }

  Object.defineProperty(concat, "name", {value: "concat", configurable: true});
  Object.assign(Buffer, {concat});
}
