// Minimal deterministic host globals for the framework HBC benchmark.
const origErr = typeof globalThis.console === "object" && globalThis.console && typeof globalThis.console.error === "function"
  ? globalThis.console.error
  : function () {};
globalThis.console = { log: function () {}, warn: function () {}, error: origErr };
globalThis.queueMicrotask = function (callback) { Promise.resolve().then(callback); };
globalThis.setTimeout = function (callback) { Promise.resolve().then(callback); return 0; };
globalThis.clearTimeout = function () {};
globalThis.requestAnimationFrame = function (callback) { Promise.resolve().then(function () { callback(Date.now()); }); return 0; };
globalThis.cancelAnimationFrame = function () {};
