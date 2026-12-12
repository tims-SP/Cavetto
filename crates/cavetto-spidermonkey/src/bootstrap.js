// Split microtasks from actual user Promise rejections. Report the first
// uncaught microtask exception to the host at the framework checkpoint.
(() => {
  let failure;
  globalThis.queueMicrotask = callback => {
    if (typeof callback !== "function") throw new TypeError("Expected a function");
    Promise.resolve().then(() => {
      try { callback(); } catch (error) { failure ??= { error }; }
    });
  };
  globalThis.__cavettoCheckpoint = () => {
    if (failure) throw failure.error;
    if (typeof globalThis.__cavettoTick === "function") globalThis.__cavettoTick();
  };
  const log = level => (...args) => {
    if (typeof globalThis.__cavettoLog === "function") {
      __cavettoLog(level, args.map(String).join(" ").slice(0, 4096));
    }
  };
  globalThis.console = Object.freeze({
    debug: log("debug"), log: log("log"), info: log("info"), warn: log("warn"), error: log("error")
  });
})();
