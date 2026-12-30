// Spec: docs/specs/node-compat.md
// Listener inspection is independent of the application async resource provider.
import {EventEmitter} from "node:events";
import {eventTargetSnapshots} from "./message-events.ts";
import {received} from "./argument-errors.ts";
import {setTargetLimit, targetLimit} from "./event-target-limits.ts";
import type {Emitter, Name} from "./event-iterator.ts";
import {validateMaxListeners} from "./listener-limit.ts";
import {invalidArg} from "./event-abort-listener.ts";

export function getEventListeners(emitter: Emitter, eventName: Name) {
  const source = emitter as EventEmitter;
  if (typeof source.listeners === "function") return source.listeners(eventName);
  const snapshot = eventTargetSnapshots(emitter, eventName);
  if (snapshot) return snapshot;
  throw invalidTarget("emitter", emitter);
}
function invalidTarget(name: string, value: unknown) {
  return invalidArg(`The "${name}" argument must be an instance of EventEmitter or EventTarget. Received ${received(value)}`);
}
export function getMaxListeners(target: Emitter) {
  if (typeof (target as EventEmitter | null)?.getMaxListeners === "function")
    return EventEmitter.prototype.getMaxListeners.call(target);
  const value=targetLimit(target);
  if (value === undefined) throw invalidTarget("emitter", target);
  return value;
}
export function setMaxListeners(count = EventEmitter.defaultMaxListeners, ...targets: Emitter[]) {
  validateMaxListeners(count);
  if (!targets.length) {
    EventEmitter.defaultMaxListeners = count;
    return;
  }
  for (const target of targets) {
    if (targetLimit(target) !== undefined) setTargetLimit(target, count);
    else if (typeof (target as EventEmitter | null)?.setMaxListeners === "function") (target as EventEmitter).setMaxListeners(count);
    else throw invalidTarget("eventTargets", target);
  }
}
