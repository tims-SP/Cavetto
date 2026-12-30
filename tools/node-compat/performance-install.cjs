// Spec: docs/specs/node-compat.md
const perf = __CAVETTO_WEB__ || __CAVETTO_CHILD__ ? require("./web-performance.ts") : require("./performance.ts");
for (const key of ["performance", "Performance", "PerformanceEntry", "PerformanceMark", "PerformanceMeasure",
  "PerformanceObserver", "PerformanceObserverEntryList", "PerformanceResourceTiming"]) {
  globalThis[key] = perf[key];
}
module.exports = perf;
