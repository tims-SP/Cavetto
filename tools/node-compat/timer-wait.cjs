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

function validateOptions(options) {
  if (options === null || typeof options !== "object" || Array.isArray(options)) {
    throw invalidArgType("options", "object", options);
  }
  if (options.ref !== undefined && typeof options.ref !== "boolean") {
    throw invalidArgType("options.ref", "boolean", options.ref);
  }
  const signal = options.signal;
  if (signal !== undefined && !isAbortSignal(signal)) {
    throw invalidArgType("options.signal", "AbortSignal", signal);
  }
  const { ref = true } = options;
  if (signal?.aborted) throw abortError(signal);
  return { signal, ref };
}

function validateDelay(delay) {
  if (delay !== undefined && typeof delay !== "number") {
    throw invalidArgType("delay", "number", delay);
  }
}

function wait(schedule, delay, value, options = {}, immediate = false) {
  return new Promise((resolve, reject) => {
    if (!immediate) validateDelay(delay);
    const { signal, ref } = validateOptions(options);
    let removeAbort;
    const finish = () => {
      removeAbort?.();
      resolve(value);
    };
    const handle = immediate ? schedule(finish) : schedule(finish, delay);
    if (ref === false) handle.unref();
    const abort = () => {
      handle.close();
      reject(abortError(signal));
    };
    if (signal) removeAbort = resistAbort(signal, abort);
  });
}

module.exports = { withCodeString, abortError, validateDelay, validateOptions, wait };
