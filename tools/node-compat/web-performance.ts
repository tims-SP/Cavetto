// Spec: docs/specs/node-compat.md
// Web Preview and ordinary Workers share a realm-local timeline. No event-loop
// statistics, histograms or operating system counters can be inferred from it.
export {
  Performance,
  PerformanceEntry,
  PerformanceMark,
  PerformanceMeasure,
  PerformanceObserver,
  PerformanceObserverEntryList,
  PerformanceResourceTiming,
  performance,
  timerify,
} from "./performance.ts";
