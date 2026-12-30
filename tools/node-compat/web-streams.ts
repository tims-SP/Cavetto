// Spec: docs/specs/node-compat.md
import * as streams from "web-streams-polyfill";
import {inspect} from "node:util";
import {received} from "./argument-errors.ts";

export {streams};

type Method = "getReader" | "values" | "cancel" | "getWriter" | "close" | "abort";

function readerOptions(key: "values" | "getReader", options: unknown) {
  if (options == null) return undefined;
  if (typeof options !== "object" && typeof options !== "function") {
    throw Object.assign(new TypeError('The "options" argument must be of type object. Received ' + received(options)),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
  if (key === "values") return {preventCancel: !!Reflect.get(options, "preventCancel")};
  const mode = Reflect.get(options, "mode");
  if (mode === undefined) return undefined;
  if (`${mode}` !== "byob") {
    throw Object.assign(new TypeError("The property 'options.mode' is invalid. Received " + inspect(mode)),
      {code: "ERR_INVALID_ARG_VALUE"});
  }
  return {mode: "byob"};
}

function guard(name: "ReadableStream" | "WritableStream", keys: Method[]): void {
  const proto = streams[name].prototype;
  const locked = Object.getOwnPropertyDescriptor(proto, "locked")!.get!;

  function isLocked(receiver: unknown): boolean {
    try {
      return locked.call(receiver);
    } catch {
      throw Object.assign(new TypeError('Value of "this" must be of type ' + name), {code: "ERR_INVALID_THIS"});
    }
  }

  for (const key of keys) {
    const descriptor = Object.getOwnPropertyDescriptor(proto, key)!;
    const original = descriptor.value;
    const asynchronous = key === "cancel" || key === "abort" || key === "close";
    const value = {
      [key](this: unknown, ...args: unknown[]) {
        try {
          let busy = isLocked(this);
          if ((key === "getReader" || key === "values") && args[0] != null) {
            // Validate the receiver first. A getter or mode conversion can
            // acquire or release a lock, so pass only normalized options on.
            args[0] = readerOptions(key, args[0]);
            busy = isLocked(this);
          }
          if (busy) {
            throw Object.assign(new TypeError("Invalid state: " + name + " is locked"), {code: "ERR_INVALID_STATE"});
          }
          return Reflect.apply(original, this, args);
        } catch (error) {
          if (asynchronous) return Promise.reject(error);
          throw error;
        }
      },
    }[key];
    Object.defineProperty(value, "length", {value: original.length, configurable: true});
    Object.defineProperty(proto, key, {...descriptor, value});
    // Preserve the alias without intercepting iterator overrides on instances.
    if (key === "values") Object.defineProperty(proto, Symbol.asyncIterator, {value});
  }
}

guard("ReadableStream", ["values", "getReader", "cancel"]);
guard("WritableStream", ["getWriter", "abort", "close"]);
