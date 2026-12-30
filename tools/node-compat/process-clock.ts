// Spec: docs/specs/node-compat.md
// Bind each process object to its realm's monotonic millisecond provider.
// Keep host selection outside this module so Web never imports the native bridge.
const floor = Math.floor;
const bigint = BigInt;
const isArray = Array.isArray;

export function processClock(elapsed: () => number) {
  function hrtime(time?: unknown): [number, number] {
    const ms = elapsed();
    // Split before scaling. Converting the entire lifetime to a Number of
    // nanoseconds would cease to be integer-safe on long-running hosts.
    let seconds = floor(ms / 1000);
    let nanos = floor((ms - seconds * 1000) * 1e6);
    if (time !== undefined) {
      if (!isArray(time)) {
        const {received} = require("./argument-errors.ts");
        throw Object.assign(new TypeError(
          'The "time" argument must be an instance of Array. Received ' + received(time),
        ), {code: "ERR_INVALID_ARG_TYPE"});
      }
      if (time.length !== 2) {
        throw require("./buffer-read.ts").outOfRange("time", "2", time.length);
      }
      seconds -= time[0];
      nanos -= time[1];
      if (nanos < 0) {
        seconds--;
        nanos += 1e9;
      }
    }
    return [seconds, nanos];
  }
  hrtime.bigint = function hrtimeBigInt() {
    const pair = hrtime();
    return bigint(pair[0]) * 1000000000n + bigint(pair[1]);
  };
  return {hrtime, uptime: () => elapsed() / 1000};
}
