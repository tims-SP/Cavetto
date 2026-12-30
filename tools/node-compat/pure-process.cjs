// Spec: docs/specs/node-compat.md
// The isolated child worker installs its own process and thread bindings.
const proc = __CAVETTO_WEB__ ? new (require("events").EventEmitter)() : {};
function nextTick(callback, ...args) {
  if (typeof callback !== "function") {
    throw Object.assign(new TypeError("callback must be a function"), {code: "ERR_INVALID_ARG_TYPE"});
  }
  if (__CAVETTO_WEB__) {
    return require("./async-context.cjs").enqueueWithResource("TickObject", callback, args, require("./web-timers.ts").enqueueTick);
  }
  if (__CAVETTO_CHILD__ && !__CAVETTO_INTERNAL_LOADER__) {
    return require("./thread-timers.ts").enqueueTick(() => callback(...args));
  }
  queueMicrotask(() => callback(...args));
}
Object.assign(proc, {
  env: __CAVETTO_WEB__ ? require("./process-env.ts").environment({}) : {}, platform: "cavetto", nextTick, cwd: () => "/",
  emitWarning: __CAVETTO_WEB__ ? require("./process-warning.ts").warningEmitter(proc, (...args) => proc.nextTick(...args))
    : message => console.warn(message),
});
if (__CAVETTO_WEB__) {
  Object.assign(proc, {
    ...require("./process-clock.ts").processClock(require("./web-timers.ts").webElapsed),
    argv: ["/cavetto", "/app/index.js"], execArgv: [],
    getBuiltinModule: require("./module-builtins.ts").getBuiltinModule,
  });
}
module.exports = proc;
