// Spec: docs/specs/node-compat.md
// Web Preview and ordinary Workers provide realm-local timelines and histograms.
// Event-loop statistics and operating system counters remain unavailable.
export {
  createHistogram,
  createSlidingWindowHistogram,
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
