// Spec: docs/specs/node-compat.md
import {inspect, types} from "node:util";
import {formatStringAssertion,installStringInspection} from "./assert-string.ts";
import {installMatchValidation} from "./assert-match.ts";
import {installStrictMessages} from "./assert-messages.ts";
import {formatSequenceDiff,installErrorAssertions} from "./assert-error.ts";
import {installAsyncAssertions} from "./assert-promises.ts";
import {installFailureAssertions} from "./assert-failure.ts";
import assert from "node:assert";
type Invocation = {arguments: readonly unknown[]; thisArg: unknown};
type Check = {expected: number; stack: Error; calls: Invocation[]};
type Fn = (...args: unknown[]) => unknown;
let warned = false;
class CallTracker {
  #checks = new Map<Fn, Check>();
  constructor() {
    if (!warned && process.emitWarning) {
      warned = true;
      process.emitWarning("assert.CallTracker is deprecated.", "DeprecationWarning", "DEP0173");
    }
  }
  calls(fn?: Fn | number, expected = 1) {
    if ((process as NodeJS.Process & {_exiting?: boolean})._exiting)
      throw Object.assign(new Error("Cannot track calls during exit"), {code: "ERR_UNAVAILABLE_DURING_EXIT"});
    if (typeof fn === "number") { expected = fn; fn = undefined; }
    if (typeof expected !== "number" || (fn !== undefined && typeof fn !== "function"))
      throw Object.assign(new TypeError("Invalid function or expected count"), {code:"ERR_INVALID_ARG_TYPE"});
    if (!Number.isInteger(expected) || expected < 1 || expected > 0xffffffff)
      throw Object.assign(new RangeError("Expected a positive call count"), {code:"ERR_OUT_OF_RANGE"});
    const check: Check = {expected, calls: [], stack: new Error()};
    const handler: ProxyHandler<Fn> & {__proto__: null} = {
      __proto__: null,
      apply(target, thisArg, args) {
        check.calls.push(Object.freeze({arguments: Object.freeze(args), thisArg}));
        return Reflect.apply(target, thisArg, args);
      },
    };
    const proxy = new Proxy(fn ?? function calls() { return undefined; }, handler);
    this.#checks.set(proxy, check);
    return proxy;
  }
  #lookup(fn: Fn) {
    const entry = this.#checks.get(fn);
    if (!entry) throw Object.assign(new TypeError("Untracked function"), {code:"ERR_INVALID_ARG_VALUE"});
    return entry;
  }
  getCalls(fn: Fn) { return Object.freeze(this.#lookup(fn).calls.slice()); }
  reset(fn?: Fn) {
    if (fn !== undefined) this.#lookup(fn).calls.length = 0;
    else for (const check of this.#checks.values()) check.calls.length = 0;
  }
  report() {
    const failures = [];
    for (const [fn, {expected, stack, calls}] of this.#checks) {
      const actual = calls.length;
      if (actual === expected) continue;
      const operator = fn.name || "calls";
      const message = `Expected the ${operator} function to be executed ${expected} time(s) but was executed ${actual} time(s).`;
      failures.push({message, actual, expected, operator, stack});
    }
    return failures;
  }
  verify() {
    const errors = this.report();
    if (!errors.length) return;
    const message = errors.length === 1 ? errors[0]!.message : "Functions were not called the expected number of times";
    const error = new assert.AssertionError({message});
    errors.forEach((item, i) => {
      for (const [name, value] of Object.entries(item)) Reflect.set(error, (name === "stack" ? "stack trace" : name)+" "+i, value);
    });
    throw error;
  }
}

type Compare = (actual: unknown, expected: unknown) => boolean;
// Node consumes the first unused match in insertion order.
function subset(actual: unknown[], expected: unknown[], equals: Compare) {
  if (actual.length < expected.length) return false;
  const used = new Set<number>();
  for (const item of expected) {
    const index = actual.findIndex((value,i) => !used.has(i) && equals(value,item));
    if (index === -1) return false;
    used.add(index);
  }
  return true;
}

export function installAssertions(strictEqual: Compare) {
  installFailureAssertions();
  installAsyncAssertions();
  strictEqual = installErrorAssertions(strictEqual);
  function compare(actual: unknown, expected: unknown, partial: boolean) {
    // Paired active-path memo maps: while a pair (a, b) is on the current recursion path,
    // encountering the same pair again means both sides share the same backedge. If either
    // side is already active but paired with a different partner, the cycle is unpaired.
    const activeActual = new Map<object, object>();
    const activeExpected = new Map<object, object>();
    function equal(a: unknown, b: unknown): boolean {
      if (Object.is(a, b)) return true;
      if (!a || !b || typeof a !== "object" || typeof b !== "object") return false;
      if (activeExpected.has(b)) return activeExpected.get(b) === a;
      if (activeActual.has(a)) return false;
      const date = !partial && types.isDate(a);
      if (date) {
        if (!types.isDate(b) || Reflect.get(a,Symbol.toStringTag) !== Reflect.get(b,Symbol.toStringTag) ||
            !Object.is(Date.prototype.getTime.call(a), Date.prototype.getTime.call(b))) return false;
      } else if ((!partial && types.isDate(b)) ||
                 Object.prototype.toString.call(a) !== Object.prototype.toString.call(b)) return false;
      activeActual.set(a, b);
      activeExpected.set(b, a);
      try {
        if (a instanceof Set && b instanceof Set) {
          if ((!partial && a.size !== b.size) || !subset([...a], [...b], equal)) return false;
        } else if (a instanceof Map && b instanceof Map) {
          if ((!partial && a.size !== b.size) || !subset([...a], [...b], (x,y) => {
            const left = x as [unknown,unknown], right = y as [unknown,unknown];
            return equal(left[0],right[0]) && equal(left[1],right[1]);
          })) return false;
        } else if (Array.isArray(a) && Array.isArray(b)) {
          if ((!partial && a.length !== b.length) || a.length < b.length) return false;
          let i = 0;
          for (let j = 0; j < b.length; j++) {
            if (partial && !(j in b)) continue;
            while (i < a.length && ((i in a) !== (j in b) || !equal(a[i],b[j]))) i++;
            if (++i > a.length) return false;
          }
        } else if (ArrayBuffer.isView(a) && ArrayBuffer.isView(b) ||
                   a instanceof ArrayBuffer && b instanceof ArrayBuffer ||
                   typeof SharedArrayBuffer !== "undefined" && a instanceof SharedArrayBuffer && b instanceof SharedArrayBuffer) {
          const elements = (view: ArrayBufferView | ArrayBufferLike): ArrayLike<unknown> => {
            if (!ArrayBuffer.isView(view)) return new Uint8Array(view);
            if (view instanceof DataView) return new Uint8Array(view.buffer,view.byteOffset,view.byteLength);
            return view as unknown as ArrayLike<unknown>;
          };
          const left = elements(a), right = elements(b);
          if (!partial && left.length !== right.length || left.length < right.length) return false;
          let next = 0;
          for (let k = 0; k < left.length && next < right.length; k++) {
            if (Object.is(left[k],right[next])) next++;
          }
          if (next !== right.length) return false;
        } else if (!date && Object.prototype.toString.call(a) !== "[object Object]") {
          return strictEqual(a,b);
        }
        const keys = (obj: object) => Reflect.ownKeys(obj).filter(key =>
          Object.prototype.propertyIsEnumerable.call(obj,key) &&
          !((Array.isArray(obj) || ArrayBuffer.isView(obj)) && typeof key === "string" && /^(0|[1-9]\d*)$/.test(key) &&
            Number(key) < 0xffffffff));
        const expectedKeys = keys(b);
        return (partial || keys(a).length === expectedKeys.length) &&
          expectedKeys.every(key => (date || Array.isArray(a) ? Object.prototype.propertyIsEnumerable.call(a,key) : Object.hasOwn(a,key)) &&
            equal(Reflect.get(a,key),Reflect.get(b,key)));
      } finally {
        activeActual.delete(a);
        activeExpected.delete(b);
      }
    }
    return equal(actual, expected);
  }
  const isPartialDeepStrictEqual = (a: unknown,b: unknown) => compare(a,b,true);
  function partialDeepStrictEqual(actual: unknown, expected: unknown, message?: string | Error) {
    if (arguments.length < 2) throw Object.assign(new TypeError("Expected two arguments"), {code:"ERR_MISSING_ARGS"});
    if (isPartialDeepStrictEqual(actual,expected)) return;
    if (message instanceof Error) throw message;
    throw new assert.AssertionError({actual,expected,operator:"partialDeepStrictEqual",...(message === undefined ? {} : {message})});
  }
  const options = new WeakMap<object, {diff:string; skipPrototype:boolean}>();
  function Assert(this: object, config?: {strict?: boolean; diff?: string; skipPrototype?: boolean}) {
    if (!new.target) throw Object.assign(new TypeError("Use new Assert()"), {code:"ERR_CONSTRUCT_CALL_REQUIRED"});
    const {diff = "simple", strict = true, skipPrototype = false} = config ?? {};
    if (diff !== "simple" && diff !== "full") throw Object.assign(new TypeError("The property 'options.diff' must be one of: 'simple', 'full'. Received "+inspect(diff)), {code:"ERR_INVALID_ARG_VALUE"});
    options.set(this,{diff,skipPrototype});
    Object.assign(this,{AssertionError: assert.AssertionError});
    if (strict) for (const [alias,key] of Object.entries({equal:"strictEqual",notEqual:"notStrictEqual",deepEqual:"deepStrictEqual",notDeepEqual:"notDeepStrictEqual"}))
      Reflect.set(this,alias,Reflect.get(this,key));
  }
  for (const api of [assert,assert.strict]) Object.assign(api,{Assert,CallTracker,partialDeepStrictEqual});
  installStrictMessages();
  installMatchValidation();
  installStringInspection();
  for (const [key,method] of Object.entries(assert)) {
    if (["strict","Assert","AssertionError","CallTracker"].includes(key) || typeof method !== "function") continue;
    Object.defineProperty(Assert.prototype,key,{writable:true,configurable:true,value:function(this: object,...args:unknown[]) {
      const settings = options.get(this);
      try {
        if (settings?.skipPrototype && args.length >= 2 && (key === "deepStrictEqual" || key === "notDeepStrictEqual")) {
          if (compare(args[0],args[1],false) === (key === "deepStrictEqual")) return;
          if (args[2] instanceof Error) throw args[2];
          const error = new assert.AssertionError({actual:args[0],expected:args[1],operator:key,...(typeof args[2] === "string" ? {message:args[2]} : {})});
          if (key==="deepStrictEqual" && error.generatedMessage && Array.isArray(args[0]) && Array.isArray(args[1]))
            error.message=formatSequenceDiff(args[0],args[1]) ?? error.message;
          throw error;
        }
        return Reflect.apply(method,assert,args);
      } catch (error) {
        if (error instanceof assert.AssertionError && error!==args[2] &&
            !(key === "ok" && error === args[1]) &&
            !(key === "fail" && args.length === 1 && error === args[0])) {
          const diff=settings?.diff ?? "simple";
          Object.assign(error,{diff});
          formatStringAssertion(error,diff);
        }
        throw error;
      }
    }});
  }
  return {isPartialDeepStrictEqual,isDeepStrictEqual:(a: unknown,b: unknown,skipPrototype = false) =>
    skipPrototype ? compare(a,b,false) : strictEqual(a,b)};
}
