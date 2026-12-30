// Spec: docs/specs/node-compat.md
// The isolated child worker installs its own process and thread bindings.
const proc = __CAVETTO_WEB__ ? new (require("events").EventEmitter)() : {};
function nextTick(callback, ...args) {
  if (typeof callback !== "function") {
    throw Object.assign(new TypeError("callback must be a function"), {code: "ERR_INVALID_ARG_TYPE"});
  }
  if (__CAVETTO_WEB__) {
    const {AsyncResource, enqueueMicrotask} = require("./async-context.cjs");
    const resource = new AsyncResource("TickObject");
    try {
      enqueueMicrotask(() => {
        try { resource.runInAsyncScope(callback, undefined, ...args); }
        finally { resource.emitDestroy(); }
      });
    } catch (error) {
      resource.emitDestroy();
      throw error;
    }
    return;
  }
  queueMicrotask(() => callback(...args));
}
Object.assign(proc, {
  env: {}, platform: "cavetto", nextTick, cwd: () => "/",
  emitWarning: __CAVETTO_WEB__ ? require("./process-warning.ts").warningEmitter(proc, nextTick)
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
