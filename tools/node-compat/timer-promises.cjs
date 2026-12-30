const timers = require("./timers.cjs");
const { resistAbort } = require("./abort.ts");
const { NativePromise, promiseReject, emptyOptions, withCodeString, abortError, validateDelay, validateOptions, wait } = require("./timer-wait.cjs");
// Scheduler APIs are independently selectable in MockTimers. Holding their
// real providers here avoids capturing a later per-test timer override.
const scheduleTimeout = timers.setTimeout;
const scheduleImmediate = timers.setImmediate;

const kScheduler = Symbol("kScheduler");
const kInvalidThis = "ERR_INVALID_THIS";
const kIllegalConstructor = "ERR_ILLEGAL_CONSTRUCTOR";

function setTimeout(delay, value, options = emptyOptions) { return wait(timers.setTimeout, delay, value, options); }
function setImmediate(value, options = emptyOptions) { return wait(timers.setImmediate, 0, value, options, true); }

async function* setInterval(delay, value, options = emptyOptions) {
  validateDelay(delay);
  const { signal, ref } = validateOptions(options);
  let pending = 0;
  let resume;
  const wake = (aborted) => {
    if (!resume) return;
    const resolve = resume;
    resume = undefined;
    resolve(aborted ? promiseReject(abortError(signal)) : undefined);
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
        await new NativePromise(resolve => { resume = resolve; });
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
    return wait(scheduleTimeout, delay, undefined, options);
  }

  yield() {
    if (this === null || typeof this !== "object" || this[kScheduler] !== true) {
      throw invalidThisError();
    }
    return wait(scheduleImmediate, 0, undefined, undefined, true);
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
