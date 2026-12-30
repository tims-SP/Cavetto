// Spec: docs/specs/node-compat.md
// Promise timers and scheduler.wait share validation and cancellation.
// The caller supplies its own clock without exposing a scheduler on exports.
const { received } = require("./argument-errors.ts");
const { resistAbort } = require("./abort.ts");

function withCodeString(err) {
  Object.defineProperty(err, "toString", {
    value() { return `${this.name} [${this.code}]: ${this.message}`; },
    enumerable: false,
    configurable: true,
    writable: true,
  });
  return err;
}

function abortError(signal) {
  return Object.assign(new Error("The operation was aborted", { cause: signal.reason }), {
    name: "AbortError",
    code: "ABORT_ERR",
  });
}

function invalidArgType(name, expected, actual) {
  const kind = name.includes(".") ? "property" : "argument";
  const requirement = expected==="AbortSignal" ? "an instance of AbortSignal" : "of type "+expected;
  const err = new TypeError(
    `The "${name}" ${kind} must be ${requirement}. Received ${received(actual)}`,
  );
  err.code = "ERR_INVALID_ARG_TYPE";
  return withCodeString(err);
}

function isAbortSignal(value) {
  return value !== null &&
    typeof value === "object" &&
    typeof value.aborted === "boolean" &&
    typeof value.addEventListener === "function" &&
    typeof value.removeEventListener === "function";
}

/** @type {Readonly<{signal?: AbortSignal, ref?: boolean}>} */
const emptyOptions = Object.freeze(Object.create(null));
function validateOptions(options) {
  if (options === null || typeof options !== "object" || Array.isArray(options)) {
    throw invalidArgType("options", "object", options);
  }
  const signal = options.signal;
  if (signal !== undefined && !isAbortSignal(signal)) {
    throw invalidArgType("options.signal", "AbortSignal", signal);
  }
  const { ref = true } = options;
  if (typeof ref !== "boolean") throw invalidArgType("options.ref", "boolean", ref);
  if (signal?.aborted) throw abortError(signal);
  return { signal, ref };
}

function validateDelay(delay) {
  if (delay !== undefined && typeof delay !== "number") {
    throw invalidArgType("delay", "number", delay);
  }
}

const NativePromise = Promise;
const promiseReject = NativePromise.reject.bind(NativePromise);
const promiseThen = NativePromise.prototype.then;
const apply = Reflect.apply;

function wait(schedule, delay, value, options = emptyOptions, immediate = false) {
  let removeAbort;
  const promise = new NativePromise((resolve, reject) => {
    if (!immediate) validateDelay(delay);
    const { signal, ref } = validateOptions(options);
    let fired = false;
    const finish = () => {
      fired = true;
      resolve(value);
    };
    const handle = immediate ? schedule(finish) : schedule(finish, delay);
    const abort = () => {
      if (handle._destroyed ?? fired) return;
      try { handle.close(); }
      finally { reject(abortError(signal)); }
    };
    try {
      if (ref === false) handle.unref();
      // The timer's AsyncResource init hook can abort synchronously after
      // validation and before a listener can be registered.
      if (signal?.aborted) throw abortError(signal);
      if (signal) removeAbort = resistAbort(signal, abort);
    } catch (error) {
      handle.close();
      throw error;
    }
  });
  if (removeAbort === undefined) return promise;
  // The timer may resolve with a pending thenable. Keep cancellation
  // registered until settlement without consulting user-supplied .finally.
  return new NativePromise((resolve, reject) => {
    function settle(complete, value) {
      try { removeAbort(); }
      catch (error) { reject(error); return; }
      complete(value);
    }
    apply(promiseThen, promise, [
      result => settle(resolve, result),
      error => settle(reject, error),
    ]);
  });
}

module.exports = { NativePromise, promiseReject, emptyOptions, withCodeString, abortError, validateDelay, validateOptions, wait };
