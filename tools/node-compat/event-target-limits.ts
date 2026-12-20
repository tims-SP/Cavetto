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
