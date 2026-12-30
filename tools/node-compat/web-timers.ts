// Spec: docs/specs/node-compat.md
// Each dedicated Worker has one timer heap. Only the trusted bootstrap sees
// the monotonic WASI clock. The browser owns wakeups and Worker lifetime.
import {createTimers, type TimerOperation} from "./timer-handles.ts";
import {TimerDeadlines} from "./timer-deadlines.ts";

const host = globalThis as {__cavettoTimerClock?: () => number};
const clock = host.__cavettoTimerClock;
delete host.__cavettoTimerClock;
if (typeof clock !== "function") throw new Error("Missing Web timer clock");
const elapsed = clock;
const ceil = Math.ceil;
export function webElapsed(): number {
  return elapsed();
}
const deadlines = new TimerDeadlines();
const intervals = new Map<number, number>();
const internal = new WeakSet<object>();
let serial = 0;
let cutoff = 0;
let lastId = 0;

function control(op: "now"): number;
function control(op: TimerOperation, ...args: (number | boolean)[]): boolean;
function control(op: TimerOperation | "now", ...args: (number | boolean)[]) {
  if (op === "now") return webElapsed();
  const [id, delay, repeat] = args;
  if (typeof id !== "number") return false;
  if (op === "clear") {
    deadlines.remove(id);
    return intervals.delete(id);
  }
  // ref/unref affect handle state and active resources. The browser keeps
  // this realm alive until its owner retires it, including during UI idle.
  if (op === "timer_ref") return intervals.has(id);
  if (intervals.size >= 16384) return false;
  const ms = op === "immediate" ? 0 : Number(delay);
  intervals.set(id, repeat ? ms : 0);
  deadlines.add(id, webElapsed() + ms);
  return true;
}

const handles = createTimers(control, () => ++serial, true);
export const {timer, clear} = handles;
export function activeResources() {
  return handles.activeTimers(internal);
}

// The private driver returns the next delay when called without arguments.
// A wake calls it once per callback, with a job checkpoint in between. The
// frozen cutoff and id prevent an interval or nested immediate from spinning
// inside the same turn, even when the clock has not advanced.
export function drive(first?: boolean): number | boolean {
  if (first === undefined) {
    const due = deadlines.firstDeadline();
    if (due === undefined) return -1;
    const remaining = due - webElapsed();
    return remaining > 0 ? ceil(remaining) : 0;
  }
  if (first) {
    cutoff = webElapsed();
    lastId = serial;
  }
  const id = deadlines.firstDue(cutoff);
  if (id === undefined || id > lastId) return false;
  const repeat = intervals.get(id);
  if (repeat) {
    deadlines.add(id, webElapsed() + repeat);
  } else {
    deadlines.remove(id);
    intervals.delete(id);
  }
  // Ordered delivery skips the native queue's out-of-order catch-up path.
  for (const _ of handles.fire(id)) { /* exactly one scheduled callback */ }
  return true;
}
