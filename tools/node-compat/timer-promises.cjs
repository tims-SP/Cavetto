const timers = require("./timers.cjs");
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

const kScheduler = Symbol("kScheduler");
const kInvalidThis = "ERR_INVALID_THIS";
const kIllegalConstructor = "ERR_ILLEGAL_CONSTRUCTOR";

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

function wait(delay, value, options, immediate) {
  return new Promise((resolve, reject) => {
    if (!immediate) validateDelay(delay);
    const { signal, ref } = validateOptions(options);
    let removeAbort;
    const finish = () => {
      removeAbort?.();
      resolve(value);
    };
    const handle = immediate ? timers.setImmediate(finish) : timers.setTimeout(finish, delay);
    if (ref === false) handle.unref();
    const abort = () => {
      handle.close();
      reject(abortError(signal));
    };
    if (signal) removeAbort = resistAbort(signal, abort);
  });
}
function setTimeout(delay, value, options = {}) { return wait(delay, value, options, false); }
function setImmediate(value, options = {}) { return wait(0, value, options, true); }

async function* setInterval(delay, value, options = {}) {
  validateDelay(delay);
  const { signal, ref } = validateOptions(options);
  let pending = 0;
  let resume;
  const wake = (aborted) => {
    if (!resume) return;
    const resolve = resume;
    resume = undefined;
    resolve(aborted ? Promise.reject(abortError(signal)) : undefined);
  };
  const interval = timers.setInterval(() => {
    pending += 1;
    wake(false);
  }, delay);
  let closed = false;
  let removeAbort;
  const close = () => {
    if (closed) return;
    interval.close();
    closed = true;
  };
  const abort = () => {
    try {
      close();
    } finally {
      wake(true);
    }
  };
  try {
    if (ref === false) interval.unref();
    if (signal?.aborted) throw abortError(signal);
    if (signal) removeAbort = resistAbort(signal, abort);
    while (!signal?.aborted || pending) {
      if (!pending) {
        await new Promise(resolve => { resume = resolve; });
      }
      while (pending > 0) {
        pending -= 1;
        yield value;
      }
    }
    throw abortError(signal);
  } finally {
    try {
      close();
    } finally {
      removeAbort?.();
    }
  }
}
function invalidThisError() {
  const err = new TypeError(`Value of "this" must be of type Scheduler`);
  err.code = kInvalidThis;
  err.name = "TypeError";
  return withCodeString(err);
}

class Scheduler {
  constructor() {
    const err = new TypeError("Illegal constructor");
    err.code = kIllegalConstructor;
    throw withCodeString(err);
  }

  wait(delay, options) {
    if (this === null || typeof this !== "object" || this[kScheduler] !== true) {
      throw invalidThisError();
    }
    return setTimeout(delay, undefined, options);
  }

  yield() {
    if (this === null || typeof this !== "object" || this[kScheduler] !== true) {
      throw invalidThisError();
    }
    return setImmediate();
  }
}

Object.defineProperty(Scheduler,"name",{value:"Scheduler",configurable:true});
const scheduler = Object.create(Scheduler.prototype);
scheduler[kScheduler] = true;

module.exports = {
  setTimeout,
  setImmediate,
  setInterval,
  scheduler,
};
