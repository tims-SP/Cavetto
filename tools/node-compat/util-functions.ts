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
