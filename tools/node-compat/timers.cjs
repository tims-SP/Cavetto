const {promisify} = require("util");
const {timer, clear} = __CAVETTO_CHILD__ ? require("./thread-timers.ts")
  : __CAVETTO_WEB__ ? require("./web-timers.ts") : require("./bridge.cjs");
function clearTimeout(handle) { return clear(handle); }
function clearInterval(handle) { return clear(handle); }
function clearImmediate(handle) { return clear(handle, true); }
const timers = {
  setTimeout: (fn, ms, ...args) => timer(fn, ms, false, args),
  clearTimeout,
  setInterval: (fn, ms, ...args) => timer(fn, ms, true, args),
  clearInterval,
  setImmediate: (fn, ...args) => timer(fn, 0, false, args, true),
  clearImmediate,
};
for (const [name, fn] of Object.entries(timers)) {
  Object.defineProperty(fn, "name", {value: name, configurable: true});
}
Object.defineProperty(timers.setTimeout, promisify.custom, {
  get: () => require("./timer-promises.cjs").setTimeout,
  enumerable: true,
  configurable: false,
});
Object.defineProperty(timers.setImmediate, promisify.custom, {
  get: () => require("./timer-promises.cjs").setImmediate,
  enumerable: true,
  configurable: false,
});
Object.defineProperty(timers, "promises", {
  get: () => require("./timer-promises.cjs"),
  enumerable: true,
  configurable: true,
});
module.exports = timers;
