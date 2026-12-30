// Spec: docs/specs/node-compat.md
// Main application realms own their environment data. Only snapshots cross into a worker.
export const isMainThread = true;
export const isInternalThread = false;
export const threadName = "";
export const resourceLimits = {};
export const threadId = 0;
export const parentPort = null;
export const workerData = null;
export const environment = new Map<unknown, unknown>();

export function setEnvironmentData(key: unknown, value?: unknown) {
  if (value === undefined) environment.delete(key);
  else environment.set(key, value);
}
export function getEnvironmentData(key: unknown) { return environment.get(key); }
