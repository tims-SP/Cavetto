// Spec: docs/rfcs/APPLICATION_TASK_EVENT_DESIGN.md
import type { JsonValue } from "./storage.ts";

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
  | { readonly ok: false; readonly code: "UNSUPPORTED_CAPABILITY" };

/**
 * Read the unconsumed result for an existing task. A successful read does not
 * advance the stored cursor. The consumer commits it with the business effect.
 *
 * Until the host exposes the trusted task reader, this operation is
 * unsupported. App storage and the generic capability hook grant no Task access.
 */
export async function readAdmissionResult(_checkpoint: AdmissionCheckpoint): Promise<AdmissionResultRead> {
  return { ok: false, code: "UNSUPPORTED_CAPABILITY" };
}
