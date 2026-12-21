// Spec: docs/specs/node-compat.md
// Shared by the runtime and separately bundled upstream diagnostics.
export const kTimeout = Symbol.for("cavetto.node.timeout");

// Used by upstream internal/timers consumers. Keep this out of the public registry.
export function setUnrefTimeout(callback: (...args: unknown[]) => void, delay?: number, ...args: unknown[]) {
  return setTimeout(callback, delay, ...args).unref();
}
