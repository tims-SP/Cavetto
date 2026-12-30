// Spec: docs/specs/node-compat.md
// Only ordinary predeclared worker entries receive this clock from the host.
// The loader has a separate bundle and no clock, timer modules or wake entry.
import {createLocalTimers, createTickQueue, installTimerGlobals} from "./local-timers.ts";
import {processClock} from "./process-clock.ts";

const host = globalThis as {__cavettoThreadClock?: () => number};
const clock = host.__cavettoThreadClock;
delete host.__cavettoThreadClock;
if (typeof clock !== "function") throw new Error("Missing worker timer clock");
const elapsed = clock;
// The host roots this function before the bootstrap removes the binding.
// Older bundles and the loader have no tick entry on their clock.
const ticks = createTickQueue();
export const enqueueTick = ticks.enqueue;
Object.defineProperty(elapsed, "drain", {value: ticks.drain});
export function workerElapsed() { return elapsed(); }
const local = createLocalTimers(elapsed);
export const {timer, clear, hasRef, delay, markInternal} = local;
export function runOne() {
  local.fire(true);
}

export function install() {
  installTimerGlobals();
  // Message events import AbortSignal before child-port finishes loading.
  // Install the real scheduling provider before those imports capture it.
  globalThis.DOMException ??= require("./dom-exception.ts").DomError;
  const abort = require("./abort.ts");
  globalThis.AbortController = abort.AbortController;
  globalThis.AbortSignal = abort.AbortSignal;
  Object.assign(process, processClock(elapsed), {getActiveResourcesInfo: local.activeResources});
}
