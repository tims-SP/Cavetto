// Spec: docs/specs/node-compat.md
// process.kill only reaches live children launched by this realm. The host
// owns the pid and the launch id; the public pid and child.kill are never read.
import { rpc } from "./bridge.cjs";

const signals: Record<string, number> = require("./linux-constants.json").os.signals;
const supported = ["SIGKILL", "SIGTERM", "SIGINT", "SIGHUP"] as const;
const launches = new Map<number, number>();

function invalidPid(pid: unknown): never {
  throw Object.assign(new TypeError('The "pid" argument must be of type number. Received ' + String(pid)), {
    code: "ERR_INVALID_ARG_TYPE",
  });
}

function unknownSignal(signal: unknown): never {
  throw Object.assign(new TypeError("Unknown signal: " + String(signal)), {
    code: "ERR_UNKNOWN_SIGNAL",
  });
}

function errno(code: string): never {
  throw Object.assign(new Error("kill " + code), { code, syscall: "kill" });
}

// Node accepts any int32 pid, including zero and negatives. This realm has no
// system pids and no process groups, so those are denied rather than signaled.
export function kill(pid: unknown, signal?: unknown): true {
  if (typeof pid !== "number" || !Number.isInteger(pid) || pid !== (pid | 0)) invalidPid(pid);
  if (pid <= 0) errno("EPERM");

  let name: string;
  if (signal === undefined) name = "SIGTERM";
  else if (typeof signal === "number") {
    if (!Number.isInteger(signal) || signal !== (signal | 0)) invalidPid(signal);
    if (signal === 0) {
      if (!launches.has(pid)) errno("ESRCH");
      return true;
    }
    const found = Object.keys(signals).find(key => signals[key] === signal);
    if (found === undefined) unknownSignal(signal);
    name = found;
  } else if (typeof signal === "string") {
    if (!Object.hasOwn(signals, signal)) unknownSignal(signal);
    name = signal;
  } else {
    throw Object.assign(new TypeError('The "signal" argument must be of type number or string. Received ' + String(signal)), {
      code: "ERR_INVALID_ARG_TYPE",
    });
  }

  if (!(supported as readonly string[]).includes(name)) errno("ENOTSUP");
  const id = launches.get(pid);
  if (id === undefined) errno("ESRCH");
  const sent: boolean = rpc("child_kill", id, name);
  if (!sent) errno("ESRCH");
  return true;
}

// Recorded after a successful launch and before any user callback can run.
export function launched(pid: number, id: number) {
  launches.set(pid, id);
}

// The host reports the terminal event once; the pid is no longer live after it.
// Only remove the entry when it still names this launch, so a reused pid that
// already belongs to a newer child is never forgotten.
export function exited(pid: number, id: number) {
  if (launches.get(pid) === id) launches.delete(pid);
}
