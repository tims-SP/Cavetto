const {timer, clear} = require("./bridge.cjs");
const timers = {
  setTimeout: (fn, ms, ...args) => timer(fn, ms, false, args),
  clearTimeout: clear,
  setInterval: (fn, ms, ...args) => timer(fn, ms, true, args),
  clearInterval: clear,
  setImmediate: (fn, ...args) => timer(fn, 0, false, args, true),
  clearImmediate: clear,
};
Object.defineProperty(timers, "promises", {get: () => require("./timer-promises.cjs")});
module.exports = timers;
