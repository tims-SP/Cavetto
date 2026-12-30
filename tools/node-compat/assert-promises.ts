// Spec: docs/specs/node-compat.md
import assert from "node:assert";
import { received } from "./argument-errors.ts";
import { inspect, types } from "node:util";

type PromiseFn = () => Promise<unknown>;
type PromiseOrFn = Promise<unknown> | PromiseFn;
type Validation = string | RegExp | ((value: unknown) => boolean) | object | Error | undefined;

const fulfilled = Symbol("fulfilled");

function isPromise(value: unknown): value is Promise<unknown> {
  if (types.isPromise(value)) return true;
  if (typeof value !== "object" || value === null) return false;
  return typeof Reflect.get(value, "then") === "function" &&
    typeof Reflect.get(value, "catch") === "function";
}

async function waitForActual(input: unknown): Promise<unknown> {
  const value = typeof input === "function" ? (input as PromiseFn)() : input;
  if (!isPromise(value)) {
    if (typeof input === "function") {
      const name = "promiseFn";
      const receivedValue = received(value);
      throw Object.assign(new TypeError(
        `Expected instance of Promise to be returned from the "${name}" function but got ${receivedValue}.`
      ),{code:"ERR_INVALID_RETURN_VALUE"});
    }
    throw Object.assign(new TypeError(
      `The "promiseFn" argument must be of type function or an instance of Promise. Received ${received(input)}`
    ),{code:"ERR_INVALID_ARG_TYPE"});
  }
  try {
    await value;
    return fulfilled;
  } catch (error) {
    return error;
  }
}

function assertExpected(actual: unknown, error: Validation, message?: string): void {
  if (typeof error === "function" && error !== Error && !(error.prototype instanceof Error)) {
    if (error.prototype && actual instanceof error) return;
    const result: unknown = Reflect.apply(error,{},[actual]);
    if (result !== true) {
      const err = new assert.AssertionError({
        message: message ?? `The${error.name ? ' "'+error.name+'"' : ""} validation function is expected to return "true". Received ${inspect(result)}${actual instanceof Error ? "\n\nCaught error:\n\n"+String(actual) : ""}`,
        actual,
        expected: error,
        operator: "rejects",
      });
      err.generatedMessage = message === undefined;
      throw err;
    }
    return;
  }
  try {
    assert.throws(() => { throw actual; }, error as RegExp, message as string);
  } catch (err) {
    if (err === actual || err === error || err === message) throw err;
    if (err instanceof assert.AssertionError && err.operator === "throws") {
      err.operator = "rejects";
      err.actual = actual;
      err.expected = error;
      err.generatedMessage = message === undefined;
      throw err;
    }
    throw err;
  }
}

// Negative assertions distinguish a predicate returning false (propagate
// the rejection) from the predicate throwing its own error.
function matchesRejection(actual: unknown, expected: object) {
  if (typeof expected === "function") {
    if (expected.prototype !== undefined && actual instanceof expected) return true;
    if (Object.prototype.isPrototypeOf.call(Error, expected)) return false;
    return Reflect.apply(expected, {}, [actual]) === true;
  }
  if (types.isRegExp(expected)) {
    return RegExp.prototype.exec.call(expected, String(actual)) !== null;
  }
  throw Object.assign(new TypeError(
    'The "expected" argument must be of type function or an instance of RegExp. Received ' + received(expected)
  ), {code: "ERR_INVALID_ARG_TYPE"});
}

const methods = {
  async rejects(
    promiseFn: PromiseOrFn,
    error?: Validation,
    message?: string
  ): Promise<void> {
    const actual = await waitForActual(promiseFn);
    if (typeof error === "string") {
      if (arguments.length === 3) {
        throw Object.assign(new TypeError(
          `The "error" argument must be of type function or an instance of Error, RegExp, or Object. Received ${received(error)}`
        ), {code:"ERR_INVALID_ARG_TYPE"});
      }
      if (typeof actual === "object" && actual !== null) {
        const rejected = actual as {message?: unknown};
        if (rejected.message === error) {
          throw Object.assign(new TypeError(
            `The "error/message" argument is ambiguous. The error message "${rejected.message}" is identical to the message.`
          ), {code:"ERR_AMBIGUOUS_ARGUMENT"});
        }
      } else if (actual === error) {
        throw Object.assign(new TypeError(
          `The "error/message" argument is ambiguous. The error "${actual}" is identical to the message.`
        ), {code:"ERR_AMBIGUOUS_ARGUMENT"});
      }
      if (actual !== fulfilled) return;
      message = error;
      error = undefined;
    } else if (error != null && typeof error !== "object" && typeof error !== "function") {
      throw Object.assign(new TypeError(
        `The "error" argument must be of type function or an instance of Error, RegExp, or Object. Received ${received(error)}`
      ), {code:"ERR_INVALID_ARG_TYPE"});
    }
    if (actual === fulfilled) {
      const name = error && typeof error !== "string" && "name" in error && error.name ? " (" + error.name + ")" : "";
      throw new assert.AssertionError({
        message: "Missing expected rejection"+name+(message ? ": "+message : "."),
        actual: undefined, expected: error,
        operator: "rejects",
        stackStartFn: methods.rejects,
      });
    }
    if (error == null) return;
    assertExpected(actual, error, message);
  },

  async doesNotReject(
    promiseFn: PromiseOrFn,
    error?: Validation,
    message?: string
  ): Promise<void> {
    const actual = await waitForActual(promiseFn);
    if (actual !== fulfilled) {
      if (typeof error === "string") { message = error; error = undefined; }
      if (error && !matchesRejection(actual, error)) throw actual;
      const actualMessage = (actual as {message?:unknown} | null)?.message;
      throw new assert.AssertionError({
        message: `Got unwanted rejection${message ? ": "+message : "."}\nActual message: "${actualMessage}"`,
        actual,expected:error,operator: "doesNotReject",
        stackStartFn: methods.doesNotReject,
      });
    }
  }
};
export function installAsyncAssertions(): void {
  Object.assign(assert, methods);
  Object.assign(assert.strict, methods);
}
