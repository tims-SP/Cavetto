const timers = require("./timers.cjs");
function abortError(signal) {
  return Object.assign(new Error("The operation was aborted", {cause: signal.reason}), {
    name: "AbortError", code: "ABORT_ERR",
  });
}
function validate(options) {
  const invalid = name => Object.assign(new TypeError("invalid " + name), {code: "ERR_INVALID_ARG_TYPE"});
  if (!options || typeof options !== "object" || Array.isArray(options)) throw invalid("options");
  if (options.ref !== undefined && typeof options.ref !== "boolean") throw invalid("options.ref");
  const signal = options.signal;
  if (signal !== undefined && (typeof signal?.aborted !== "boolean" ||
      typeof signal.addEventListener !== "function" || typeof signal.removeEventListener !== "function")) {
    throw invalid("options.signal");
  }
  if (signal?.aborted) throw abortError(signal);
  return signal;
}
function wait(delay, value, options, immediate) {
  return new Promise((resolve, reject) => {
    const signal = validate(options);
    const finish = () => {
      signal?.removeEventListener("abort", abort);
      resolve(value);
    };
    const handle = immediate ? timers.setImmediate(finish) : timers.setTimeout(finish, delay);
    if (options.ref === false) handle.unref();
    const abort = () => {
      handle.close();
      reject(abortError(signal));
    };
    signal?.addEventListener("abort", abort, {once: true});
  });
}
function setTimeout(delay, value, options = {}) { return wait(delay, value, options, false); }
function setImmediate(value, options = {}) { return wait(0, value, options, true); }

async function* setInterval(delay, value, options = {}) {
  const signal = validate(options);
  let pending = 0;
  let resume;
  const interval = timers.setInterval(() => {
    pending += 1;
    resume?.();
  }, delay);
  if (options.ref === false) interval.unref();
  const abort = () => {
    interval.close();
    resume?.();
  };
  signal?.addEventListener("abort", abort, {once:true});
  try {
    while (!signal?.aborted || pending) {
      if (!pending) {
        await new Promise(resolve => { resume = resolve; });
        resume = undefined;
      }
      while (pending > 0) {
        pending -= 1;
        yield value;
      }
    }
    throw abortError(signal);
  } finally {
    interval.close();
    signal?.removeEventListener("abort", abort);
  }
}
module.exports = {
  setTimeout, setImmediate, setInterval,
  scheduler: {wait: (delay, options) => setTimeout(delay, undefined, options), yield: () => setImmediate()},
};
