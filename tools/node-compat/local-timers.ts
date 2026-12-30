// Spec: docs/specs/node-compat.md
// A dedicated realm owns its timer heap. The owner sleeps until the next
// deadline, delivers turns and handles termination outside application JS.
import {createTimers, type TimerOperation} from "./timer-handles.ts";
import {TimerDeadlines} from "./timer-deadlines.ts";

const ceil = Math.ceil;
const isInteger = Number.isInteger;
const maxDelay = 2147483647;

// Both dedicated hosts drain ticks before Promise jobs. Remove each entry
// before invoking it so a throw preserves the rest and callbacks may append.
export function createTickQueue() {
  type Tick = {callback: () => void; next: Tick | undefined};
  let first: Tick | undefined;
  let last: Tick | undefined;
  let draining = false;
  function enqueue(callback: () => void) {
    const entry = {callback, next: undefined};
    if (last) last.next = entry;
    else first = entry;
    last = entry;
  }
  function drain(): boolean {
    if (draining || !first) return false;
    draining = true;
    try {
      while (first) {
        const {callback, next}: Tick = first;
        first = next;
        if (!first) last = undefined;
        callback();
      }
    } finally {
      draining = false;
    }
    return true;
  }
  return {enqueue, drain};
}

// Install just the six functions before loading timers.promises. Accessing
// that getter also loads AbortSignal.timeout, which retains its provider.
export function installTimerGlobals() {
  const {setTimeout, clearTimeout, setInterval, clearInterval, setImmediate, clearImmediate}
    = require("./timers.cjs");
  Object.assign(globalThis, {setTimeout, clearTimeout, setInterval, clearInterval, setImmediate, clearImmediate});
}

export function createLocalTimers(elapsed: () => number) {
  const deadlines = new TimerDeadlines();
  const entries = new Map<number, {period: number; referenced: boolean}>();
  const internal = new WeakSet<object>();
  let references = 0;
  let serial = 0;
  let enqueueOrder = 0;
  let cutoff = 0;
  let lastId = 0;
  let nextDeadline: number | undefined;

  function schedule(id: number, ms: number) {
    deadlines.add(id, elapsed() + ms, ++enqueueOrder);
    nextDeadline = deadlines.firstDeadline();
  }

  function remove(id: number) {
    const entry = entries.get(id);
    if (!entry) return false;
    if (entry.referenced) references--;
    entries.delete(id);
    deadlines.remove(id);
    nextDeadline = deadlines.firstDeadline();
    return true;
  }

  function control(op: "now"): number;
  function control(op: TimerOperation, ...args: (number | boolean)[]): boolean;
  function control(op: TimerOperation | "now", ...args: (number | boolean)[]) {
    if (op === "now") return elapsed();
    const [id, value, repeat] = args;
    if (typeof id !== "number") return false;
    if (op === "clear") return remove(id);
    if (op === "timer_ref") {
      const entry = entries.get(id);
      if (!entry || typeof value !== "boolean") return false;
      if (entry.referenced !== value) references += value ? 1 : -1;
      entry.referenced = value;
      return true;
    }
    if (entries.size >= 16384) return false;
    const ms = op === "immediate" ? 0 : value;
    if (typeof ms !== "number" || !isInteger(ms) || ms > maxDelay ||
        (op !== "immediate" && ms < 1)) return false;
    entries.set(id, {period: repeat ? ms : 0, referenced: true});
    references++;
    schedule(id, ms);
    return true;
  }

  const handles = createTimers(control, () => ++serial, true);
  // Provider deadlines still drive wakeups and liveness. They do not
  // represent an application-created Timeout in getActiveResourcesInfo().
  function markInternal(handle: unknown) {
    if (typeof handle === "object" && handle !== null) internal.add(handle);
  }
  function activeResources() {
    return handles.activeTimers(internal);
  }

  // The host reads this after publishing the scene. Never touch user-mutable
  // Map or Array prototypes during that final read-only query.
  function delay() {
    if (nextDeadline === undefined) return -1;
    const remaining = nextDeadline - elapsed();
    // Sub-millisecond precision can round the maximum delay up by one.
    if (remaining >= maxDelay) return maxDelay;
    return remaining > 0 ? ceil(remaining) : 0;
  }

  // A wake calls this once per callback, with a job checkpoint in between.
  // Freeze the cutoff and id so nested immediates wait for the next turn.
  function fire(first: boolean) {
    if (first) {
      cutoff = elapsed();
      lastId = serial;
    }
    const id = deadlines.firstDue(cutoff);
    if (id === undefined || id > lastId) return false;
    const {period} = entries.get(id)!;
    if (period) schedule(id, period);
    else remove(id);
    for (const _ of handles.fire(id)) { /* exactly one scheduled callback */ }
    return true;
  }

  return {timer: handles.timer, clear: handles.clear, activeResources, markInternal,
    hasRef: () => references > 0, delay, fire};
}
