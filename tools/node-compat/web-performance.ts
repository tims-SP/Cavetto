// Spec: docs/specs/node-compat.md
// Only the realm-local timeline is available in Web Preview. No event-loop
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
