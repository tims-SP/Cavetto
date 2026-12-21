// Spec: docs/specs/node-compat.md
import * as streams from "web-streams-polyfill";
import {inspect} from "node:util";
import {received} from "./argument-errors.ts";

export {streams};

const {ReadableStream} = streams;
const proto = ReadableStream.prototype;
const lockedGetter = Object.getOwnPropertyDescriptor(proto, "locked")!.get!;

function lockError(): TypeError {
  return Object.assign(new TypeError("Invalid state: ReadableStream is locked"), {code: "ERR_INVALID_STATE"});
}

function isLocked(receiver: unknown): boolean {
  try {
    return lockedGetter.call(receiver);
  } catch {
    return false;
  }
}

function decorate(key: "values" | "getReader", original: (...args: unknown[]) => unknown): (...args: unknown[]) => unknown {
  const wrapped = {
    wrapped(this: unknown, ...args: unknown[]) {
      if (isLocked(this)) {
        // Node reads options before acquiring the lock. A getter can even
        // release the reader, so never read the same property twice.
        const options = args[0];
        if (options != null) {
          if (typeof options !== "object" && typeof options !== "function") {
            throw Object.assign(new TypeError('The "options" argument must be of type object. Received ' + received(options)), {code: "ERR_INVALID_ARG_TYPE"});
          }
          if (key === "getReader") {
            const mode = Reflect.get(options, "mode");
            if (mode !== undefined && mode !== "byob") {
              throw Object.assign(new TypeError("The property 'options.mode' is invalid. Received " + inspect(mode)), {code: "ERR_INVALID_ARG_VALUE"});
            }
            args[0] = {mode};
          } else {
            args[0] = {preventCancel: Reflect.get(options, "preventCancel")};
          }
        }
        if (isLocked(this)) throw lockError();
      }
      return Reflect.apply(original, this, args);
    },
  }.wrapped;
  Object.defineProperty(wrapped, "length", {value: original.length, configurable: true});
  Object.defineProperty(wrapped, "name", {value: original.name, configurable: true});
  return wrapped;
}

// Keep values() and Symbol.asyncIterator identical. Consumers must use the
// iterator selected by the caller, including overrides on a locked stream.
for (const key of ["values", "getReader"] as const) {
  const descriptor = Object.getOwnPropertyDescriptor(proto, key)!;
  const value = decorate(key, descriptor.value);
  Object.defineProperty(proto, key, {...descriptor, value});
  if (key === "values") Object.defineProperty(proto, Symbol.asyncIterator, {value});
}
