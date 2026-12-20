// Spec: docs/specs/node-compat.md
// Capture the per-realm native termination hook before the worker entry runs.
const host = globalThis as typeof globalThis & {__cavettoNodeExit?: (code: number) => never};
const exitHook = host.__cavettoNodeExit;
delete host.__cavettoNodeExit;
if (typeof exitHook !== "function") throw new Error("Worker termination unavailable");
const terminate = exitHook;

let notified = false;

export function exitCode() {
  return Number(process.exitCode ?? 0) & 255;
}

// Natural shutdown drains jobs. A nested explicit exit may change the code,
// but must not notify listeners twice.
export function notifyExit() {
  if (notified) return;
  notified = true;
  process.emit("exit", exitCode());
}

export function exit(code: unknown = process.exitCode ?? 0): never {
  if (typeof code === "string" && code.trim() !== "") code = Number(code);
  if (typeof code !== "number") {
    throw Object.assign(new TypeError("Expected an integer exit code"), {code: "ERR_INVALID_ARG_TYPE"});
  }
  if (!Number.isSafeInteger(code)) {
    throw Object.assign(new RangeError("Invalid exit code"), {code: "ERR_OUT_OF_RANGE"});
  }
  process.exitCode = code;
  notifyExit();
  return terminate(exitCode());
}
