// Spec: docs/specs/node-compat.md
// Only the trusted bootstrap sees the monotonic WASI clock. The browser
// keeps this Worker alive until its owner retires it, even for unref timers.
import {createLocalTimers, createTickQueue} from "./local-timers.ts";

const host = globalThis as {__cavettoTimerClock?: () => number};
const clock = host.__cavettoTimerClock;
delete host.__cavettoTimerClock;
if (typeof clock !== "function") throw new Error("Missing Web timer clock");
const elapsed = clock;
export function webElapsed(): number {
  return elapsed();
}
const local = createLocalTimers(webElapsed);
export const {timer, clear, activeResources} = local;

const ticks = createTickQueue();
export const enqueueTick = ticks.enqueue;

// No arguments queries the next delay. A boolean wake handles one callback.
// Null drains nextTick callbacks at the Promise queue checkpoints.
export function drive(first?: boolean | null): number | boolean {
  if (first === null) return ticks.drain();
  return first === undefined ? local.delay() : local.fire(first);
}
