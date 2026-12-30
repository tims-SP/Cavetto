// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";

type Ctor = Function;
type Callback = (err: unknown, ret?: unknown) => unknown;

function invalid(name: string, value: unknown): never {
  const property = name === "superCtor.prototype";
  const label = name === "last argument" ? name : '"' + name + '" ' + (property ? "property" : "argument");
  const expected = property ? "object" : "function";
  throw Object.assign(new TypeError(`The ${label} must be of type ${expected}. Received ${received(value)}`),
    {code: "ERR_INVALID_ARG_TYPE"});
}

export function inherits(ctor: Ctor, superCtor: Ctor): void {
  if (ctor == null) invalid("ctor", ctor);
  if (superCtor == null) invalid("superCtor", superCtor);
  if (superCtor.prototype === undefined) invalid("superCtor.prototype", undefined);
  Object.defineProperty(ctor, "super_", {value: superCtor, configurable: true, writable: true});
  Object.setPrototypeOf(ctor.prototype, superCtor.prototype);
}

type Promisify = ((original: unknown) => Function) & {custom: symbol};

const custom = Symbol.for("nodejs.util.promisify.custom");
const {apply, get} = Reflect;
const {defineProperties, defineProperty, getOwnPropertyDescriptors, getPrototypeOf, setPrototypeOf, values} = Object;
const push = Array.prototype.push;
const PromiseCtor = Promise;

function markPromisified(fn: Function): Function {
  const marker = {__proto__: null, value: fn, configurable: true, enumerable: false, writable: false};
  return defineProperty(fn, custom, marker);
}

// DNS and file operations already expose named results through their custom hooks.
export function createPromisify(isPromise: (value: unknown) => boolean): Promisify {
  function promisify(original: unknown): Function {
    if (typeof original !== "function") invalid("original", original);
    // Node tests the hook first, then reads it again to select the function.
    if (get(original, custom)) {
      const fn: unknown = get(original, custom);
      if (typeof fn !== "function") invalid("util.promisify.custom", fn);
      return markPromisified(fn);
    }
    const wrapped = function(this: unknown, ...args: unknown[]): Promise<unknown> {
      return new PromiseCtor((resolve, reject) => {
        const done = (error: unknown, ...results: unknown[]) => {
          if (error) reject(error);
          else resolve(results[0]);
        };
        apply(push, args, [done]);
        if (isPromise(apply(original, this, args))) {
          process.emitWarning("Calling promisify on a function that returns a Promise is likely a mistake.",
            "DeprecationWarning", "DEP0174");
        }
      });
    };
    setPrototypeOf(wrapped, getPrototypeOf(original));
    markPromisified(wrapped);
    const descriptors = getOwnPropertyDescriptors(original);
    const list = values(descriptors);
    // User code can replace the array iterator before calling promisify.
    for (let i = 0; i < list.length; i++) {
      const descriptor = list[i];
      if (descriptor) setPrototypeOf(descriptor, null);
    }
    return defineProperties(wrapped, descriptors);
  }
  defineProperty(promisify, "name", {value: "promisify", configurable: true});
  promisify.custom = custom;
  return promisify;
}

function callbackifyOnRejected(rej: unknown, cb: Callback): void {
  if (!rej) {
    const err = new Error("Promise was rejected with falsy value") as Error & {code?: string; reason?: unknown};
    err.code = "ERR_FALSY_VALUE_REJECTION";
    err.reason = rej;
    (Error as ErrorConstructor & {captureStackTrace?: (error: Error, ctor: Function) => void}).captureStackTrace?.(err, callbackifyOnRejected);
    rej = err;
  }
  cb(rej);
}

function callbackify(original: Function): Function {
  if (typeof original !== "function") invalid("original", original);
  const callbackified = function(this: unknown, ...args: unknown[]): void {
    const cb = args.pop();
    if (typeof cb !== "function") invalid("last argument", cb);
    const bound = Function.prototype.bind.call(cb, this) as Callback;
    (Reflect.apply(original, this, args) as Promise<unknown>).then(
      (ret) => process.nextTick(bound, null, ret),
      (rej) => process.nextTick(callbackifyOnRejected, rej, bound),
    );
  };
  const descriptors = Object.getOwnPropertyDescriptors(original) as Record<PropertyKey, PropertyDescriptor>;
  for (const key of Reflect.ownKeys(descriptors)) {
    Object.setPrototypeOf(descriptors[key]!, null);
  }
  if (typeof descriptors.length!.value === "number") descriptors.length!.value++;
  if (typeof descriptors.name!.value === "string") descriptors.name!.value += "Callbackified";
  Object.defineProperties(callbackified, descriptors);
  return callbackified;
}

const warnedCodes = new Set<string>();

function validateString(name: string, value: unknown): void {
  if (typeof value !== "string") {
    throw Object.assign(new TypeError(`The "${name}" argument must be of type string. Received ${received(value)}`),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
}

function wrapDeprecated(fn: Function, emit: () => void, modifyPrototype: boolean): Function {
  const deprecated = function(this: unknown, ...args: unknown[]): unknown {
    if (!process.noDeprecation) emit();
    if (new.target) return Reflect.construct(fn, args, new.target);
    return Reflect.apply(fn, this, args);
  };
  Object.defineProperty(deprecated, "name", {value:"deprecated", configurable:true});
  const length = Object.getOwnPropertyDescriptor(fn, "length");
  if (length) {
    Object.defineProperty(deprecated, "length", {
      value:length.value, writable:length.writable ?? false,
      enumerable:length.enumerable ?? false, configurable:length.configurable ?? true,
    });
  }
  if (modifyPrototype) {
    Object.setPrototypeOf(deprecated, fn);
    const prototype = fn.prototype;
    if (prototype) {
      Object.defineProperty(deprecated, "prototype",
        {value:prototype, enumerable:false, writable:true, configurable:false});
    }
  }
  return deprecated;
}

export function deprecate(fn: Function, message: string, code?: string, {modifyPrototype = true} = {}): Function {
  if (code !== undefined) validateString("code", code);
  let warned = false;
  const deprecated = wrapDeprecated(fn, () => {
    if (warned) return;
    warned = true;
    if (code === "ExperimentalWarning") {
      Reflect.apply(process.emitWarning, process, [message, code, deprecated]);
    } else if (code === undefined) {
      Reflect.apply(process.emitWarning, process, [message, "DeprecationWarning", deprecated]);
    } else if (!warnedCodes.has(code)) {
      Reflect.apply(process.emitWarning, undefined, [message, "DeprecationWarning", code, deprecated]);
      warnedCodes.add(code);
    }
  }, modifyPrototype);
  return deprecated;
}

Object.defineProperty(callbackify, "name", {value:"callbackify", configurable:true});
Object.defineProperty(inherits, "name", {value:"inherits", configurable:true});
Object.defineProperty(deprecate, "name", {value:"deprecate", configurable:true});
export {callbackify};
