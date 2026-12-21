// Spec: docs/specs/node-compat.md
import {EventEmitter} from "node:events";

// These are the public symbols on the bundled events constructor. A target
// keeps the default at construction time, unlike an EventEmitter.
const keys = EventEmitter as typeof EventEmitter & {
  kMaxEventTargetListeners: symbol;
  kMaxEventTargetListenersWarned: symbol;
};
export function setTargetLimit(target: object, value = EventEmitter.defaultMaxListeners) {
  Object.assign(target, {
    [keys.kMaxEventTargetListeners]: value,
    [keys.kMaxEventTargetListenersWarned]: false,
  });
}
export function targetLimit(target: object | undefined | null): number | undefined {
  if (target == null) return;
  const limit: unknown = (target as Record<symbol, unknown>)[keys.kMaxEventTargetListeners];
  return typeof limit === "number" ? limit : undefined;
}
export function checkTargetLimit(target: object, type: string, count: number, label?: string): void {
  const limit = targetLimit(target);
  if (limit === undefined || limit <= 0 || count <= limit) return;
  const record = target as Record<symbol, unknown>;
  if (record[keys.kMaxEventTargetListenersWarned]) return;
  record[keys.kMaxEventTargetListenersWarned] = true;
  const ctor: unknown = (target as {constructor?: unknown}).constructor;
  const name = typeof ctor === "function" && ctor.name ? ctor.name : "EventTarget";
  const warning = new Error(
    `Possible EventTarget memory leak detected. ${count} ${type} listeners added to ` +
    `${label ?? name}. MaxListeners is ${limit}. Use events.setMaxListeners() to increase limit`,
  ) as Error & {target: object; type: string; count: number};
  warning.name = "MaxListenersExceededWarning";
  warning.target = target;
  warning.type = type;
  warning.count = count;
  if (typeof process !== "undefined" && typeof process.emitWarning === "function") {
    process.emitWarning(warning);
  }
}
