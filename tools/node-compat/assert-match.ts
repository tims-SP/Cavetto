// Spec: docs/specs/node-compat.md
import assert from "node:assert";
import {received} from "./argument-errors.ts";

const regexpSourceGetter = Object.getOwnPropertyDescriptor(RegExp.prototype, "source")!.get!;

function validateRegExp(value: unknown): void {
  if (value!==RegExp.prototype) {
    try { regexpSourceGetter.call(value); return; } catch { /* missing RegExp internal slots */ }
  }
  throw Object.assign(new TypeError(
    'The "regexp" argument must be an instance of RegExp. Received ' + received(value),
  ), {code:"ERR_INVALID_ARG_TYPE"});
}

function wrap(original: typeof assert.match) {
  const handler: ProxyHandler<typeof original> & {__proto__: null} = {
    __proto__: null,
    apply(target, thisArg, argArray) {
      validateRegExp(argArray[1]);
      return Reflect.apply(target, thisArg, argArray);
    },
  };
  return new Proxy(original, handler);
}

export function installMatchValidation(): void {
  const methods = {match:wrap(assert.match),doesNotMatch:wrap(assert.doesNotMatch)};
  Object.assign(assert,methods);
  Object.assign(assert.strict,methods);
}
