// Spec: docs/rfcs/APPLICATION_TASK_EVENT_DESIGN.md
import type { JsonValue } from "./storage.ts";
import { withinLimit } from "./utf8.ts";

/** The original task and the last cursor actually committed by this consumer. */
export interface AdmissionCheckpoint {
  readonly taskId: string;
  readonly committedCursor: JsonValue;
}

/** A terminal snapshot and the cursor to persist with its business effect. */
export interface AdmissionResult {
  readonly snapshot: { readonly id: string; readonly [key: string]: JsonValue };
  readonly cursor: JsonValue;
}

export type AdmissionResultRead =
  | { readonly ok: true; readonly value: AdmissionResult | null }
  | { readonly ok: false; readonly code:
      "UNSUPPORTED_CAPABILITY" | "INVALID_ARGUMENT" | "DENIED" | "RESYNC_REQUIRED" | "READ_ERROR" };

const TASK_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const CURSOR_BYTES = 32;
const READ_ERROR = { ok: false, code: "READ_ERROR" } as const;

/** A single handler owns the one opportunity to read each task notification. */
export type AdmissionSubscription =
  | { readonly ok: true; readonly dispose: () => void }
  | { readonly ok: false; readonly code: "INVALID_ARGUMENT" | "UNSUPPORTED_CAPABILITY" | "BUSY" };

let subscriber: { readonly receive: (taskId: string) => void } | undefined;

function notify(message: unknown): boolean {
  try {
    if (!subscriber || !fields(message, "type", "taskId") || message.type !== "task.result") return false;
    const id = message.taskId;
    if (typeof id !== "string" || !TASK_ID.test(id)) return false;
    subscriber.receive(id);
    return true;
  } catch {
    return false;
  }
}

/**
 * Listen for an opportunity to read a task in this application generation.
 * @param receive - Look up the saved checkpoint and call readAdmissionResult
 * synchronously before the first await. The notice alone grants no access.
 * @returns A disposable subscription or a failure. Disposing preserves all checkpoints.
 */
export function onAdmissionAvailable(receive: (taskId: string) => void): AdmissionSubscription {
  if (typeof receive !== "function") return { ok: false, code: "INVALID_ARGUMENT" };
  if (subscriber) return { ok: false, code: "BUSY" };
  try {
    const key = "__cavettoAdmissionAvailable";
    const existing: unknown = Reflect.get(globalThis, key);
    if (typeof Reflect.get(globalThis, "__cavettoReadAdmissionResult") !== "function"
      || (existing !== notify && (existing !== undefined
        || !Reflect.defineProperty(globalThis, key, { value: notify })))) {
      return { ok: false, code: "UNSUPPORTED_CAPABILITY" };
    }
  } catch {
    return { ok: false, code: "UNSUPPORTED_CAPABILITY" };
  }
  const handle = { receive };
  subscriber = handle;
  return { ok: true, dispose() { if (subscriber === handle) subscriber = undefined; } };
}

function fields(value: unknown, ...keys: string[]): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    && Reflect.ownKeys(value).length === keys.length && keys.every(key => Object.hasOwn(value, key));
}

function cursor(value: unknown): number[] | undefined {
  if (!Array.isArray(value) || value.length !== CURSOR_BYTES) return undefined;
  const bytes: number[] = [];
  for (let index = 0; index < CURSOR_BYTES; index++) {
    if (!Object.hasOwn(value, index)) return undefined;
    const byte: unknown = value[index];
    if (typeof byte !== "number" || !Number.isInteger(byte) || byte < 0 || byte > 255) return undefined;
    bytes.push(byte);
  }
  return bytes;
}

function sameCursor(value: unknown, expected: readonly number[]): boolean {
  return cursor(value)?.every((byte, index) => byte === expected[index]) === true;
}

function count(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

// Decode the current Core wire shape. An unknown outcome must remain a failure
// so an application cannot mistake a missing commit for a successful save.
function terminal(value: unknown, taskId: string): value is AdmissionResult["snapshot"] {
  if (!fields(value, "id", "revision", "completed", "total", "status") || value.id !== taskId
    || !count(value.revision) || value.revision === 0 || !count(value.completed)
    || !count(value.total) || value.completed > value.total) return false;
  const status = value.status;
  if (status === "Cancelled") return true;
  if (fields(status, "Failed")) {
    return status.Failed === "Conflict" || status.Failed === "Io" || status.Failed === "UnknownOutcome";
  }
  if (!fields(status, "Succeeded") || value.completed !== value.total) return false;
  const receipt = status.Succeeded;
  return fields(receipt, "name", "bytes", "sha256") && receipt.bytes === value.total
    && typeof receipt.name === "string" && receipt.name.length > 0 && withinLimit(receipt.name, 200)
    && receipt.name.trim() === receipt.name && !/^[.]|[.]$|[/\\:*?"<>|\p{Cc}]/u.test(receipt.name)
    && typeof receipt.sha256 === "string" && /^[0-9a-f]{64}$/.test(receipt.sha256);
}

function decode(raw: unknown, taskId: string, committed: readonly number[]): AdmissionResultRead {
  if (typeof raw !== "string" || raw.length > 4096) return READ_ERROR;
  const reply: unknown = JSON.parse(raw);
  if (fields(reply, "code")) {
    const code = reply.code;
    if (code === "DENIED" || code === "UNSUPPORTED_CAPABILITY" || code === "RESYNC_REQUIRED") {
      return { ok: false, code };
    }
    return READ_ERROR;
  }
  if (!fields(reply, "taskId", "committedCursor", "value") || reply.taskId !== taskId
    || !sameCursor(reply.committedCursor, committed)) return READ_ERROR;
  const result = reply.value;
  if (result === null) return { ok: true, value: null };
  if (!fields(result, "snapshot", "cursor") || !terminal(result.snapshot, taskId)) return READ_ERROR;
  const next = cursor(result.cursor);
  if (!next || sameCursor(next, committed)) return READ_ERROR;
  return { ok: true, value: { snapshot: result.snapshot, cursor: next } };
}

/**
 * Read a terminal result during the host's authorized delivery turn.
 * @param checkpoint - The task ID and cursor committed with the last business effect.
 * @returns An unconsumed result, null for no new result, or an explicit failure.
 * @remarks Reading never advances the cursor or starts work. Only a dedicated
 * host delivery can supply the result. Persist the next cursor with the effect.
 */
export async function readAdmissionResult(checkpoint: AdmissionCheckpoint): Promise<AdmissionResultRead> {
  let taskId: string;
  let committed: number[];
  try {
    if (!fields(checkpoint, "taskId", "committedCursor")) return { ok: false, code: "INVALID_ARGUMENT" };
    taskId = checkpoint.taskId;
    const bytes = cursor(checkpoint.committedCursor);
    if (typeof taskId !== "string" || !TASK_ID.test(taskId) || !bytes) {
      return { ok: false, code: "INVALID_ARGUMENT" };
    }
    committed = bytes;
  } catch {
    return { ok: false, code: "INVALID_ARGUMENT" };
  }
  try {
    const read: unknown = Reflect.get(globalThis, "__cavettoReadAdmissionResult");
    if (typeof read !== "function") return { ok: false, code: "UNSUPPORTED_CAPABILITY" };
    return decode(read(JSON.stringify({ taskId, committedCursor: committed })), taskId, committed);
  } catch {
    return READ_ERROR;
  }
}
