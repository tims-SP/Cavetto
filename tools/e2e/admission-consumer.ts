// Compiled by the external npm project and installed as two signed releases by
// the native manager. The control messages let the test interrupt either step.
import {
  onAdmissionAvailable, readAdmissionResult, storage,
  type AdmissionResultRead, type JsonValue,
} from "@cavetto/sdk";

type Saved = { taskId: string; committedCursor: number[]; count: number };
const key = "checkpoint";
let mode = "read";
let observation: unknown = null;
let listening = false;

function checkpoint(value: unknown): value is Saved {
  return !!value && typeof value === "object"
    && "taskId" in value && typeof value.taskId === "string"
    && "count" in value && typeof value.count === "number" && Number.isSafeInteger(value.count)
    && "committedCursor" in value && Array.isArray(value.committedCursor)
    && value.committedCursor.length === 32
    && value.committedCursor.every(byte => Number.isInteger(byte) && byte >= 0 && byte < 256);
}

function state(): Saved {
  const result = storage.get(key);
  if (!result.ok || !checkpoint(result.value)) throw new Error("No saved checkpoint");
  return result.value;
}

// Test control has no access to the native result. Only the public listener
// below can attempt the single read while Core is delivering a notification.
Object.assign(globalThis, {
  __cavettoReceive(message: { type: string; value?: JsonValue }) {
    if (!listening && (message.type === "prepare" || message.type === "mode")) {
      const subscription = onAdmissionAvailable(observe);
      if (!subscription.ok) throw new Error(subscription.code);
      listening = true;
    }
    switch (message.type) {
      case "prepare": return checkpoint(message.value) && storage.set(key, message.value).ok;
      case "state": return JSON.stringify(state());
      case "observe": return JSON.stringify(observation);
      case "mode":
        if (typeof message.value !== "string") return false;
        mode = message.value;
        return true;
      default: return false;
    }
  },
});

function observe(taskId: string): void {
  const saved = state();
  if (saved.taskId !== taskId) throw new Error("Wrong recipient");
  const committedCursor = mode === "wrong" ? Array<number>(32).fill(0) : saved.committedCursor;
  const read = () => readAdmissionResult({ taskId, committedCursor });
  if (mode === "late") {
    void Promise.resolve().then(read).then(result => { observation = result; });
    return;
  }
  const record = (first: AdmissionResultRead, second: AdmissionResultRead): void => {
    observation = { first, second };
    if (mode !== "commit" || !first.ok || !first.value) return;
    const status = first.value.snapshot.status;
    if (!status || typeof status !== "object" || !("Succeeded" in status)) return;
    const next = { taskId, committedCursor: first.value.cursor, count: saved.count + 1 };
    observation = { first, second, committed: storage.set(key, next).ok };
  };
  void Promise.all([read(), read()]).then(([first, second]) => record(first, second));
}
