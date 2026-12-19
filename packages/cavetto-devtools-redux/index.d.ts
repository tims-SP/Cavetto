import type { Middleware, EnhancedStore } from "@reduxjs/toolkit";

/** Options for registering the Cavetto Redux observability middleware. */
export interface CavettoReduxOptions {
  storeId?: string;
  redactKeys?: string[];
  maxHistory?: number;
  onEvent?: (entry: CavettoActionRecord, snapshot: CavettoReduxSnapshot) => void;
}

/** Recorded action metadata exposed to the development runtime. */
export interface CavettoActionRecord {
  seq: number;
  type: string;
  ts: number;
  payload: unknown;
  changedSlices: Record<string, unknown>;
  stateHash: string;
  observational: boolean;
}

/** Recorded listener task metadata correlated with dispatched actions. */
export interface CavettoListenerTaskRecord {
  taskId: string;
  storeId: string;
  actionType: string;
  phase: string;
  requestSeq: number;
  meta: unknown;
  ts: number;
}

/** Deterministic snapshot of a registered Redux store. */
export interface CavettoReduxSnapshot {
  storeId: string;
  actionSeq: number;
  stateHash: string;
  recentActions: CavettoActionRecord[];
  activeTasks: CavettoListenerTaskRecord[];
  state: unknown;
}

/** Middleware plus runtime inspection helpers for a registered store. */
export type CavettoReduxMiddleware = Middleware & {
  storeId: string;
  getHistory(): CavettoActionRecord[];
  getTasks(): CavettoListenerTaskRecord[];
  publishSnapshot(state: unknown): CavettoReduxSnapshot;
  correlateTask(task: Partial<CavettoListenerTaskRecord>): CavettoListenerTaskRecord;
};

/**
 * Redacts configured keys from an arbitrary state value.
 *
 * @param value - Value to redact.
 * @param redactKeys - Key names whose values must be hidden.
 * @param depth - Maximum traversal depth; defaults to a bounded traversal.
 * @returns A redacted clone safe for diagnostics.
 */
export function redactValue(value: unknown, redactKeys?: string[], depth?: number): unknown;

/**
 * Computes a stable hash for a state value.
 *
 * @param state - State value to fingerprint.
 * @returns A deterministic hash string.
 */
export function computeStateHash(state: unknown): string;

/**
 * Diffs top-level state slices after redaction.
 *
 * @param prevState - State before the action.
 * @param nextState - State after the action.
 * @param redactKeys - Keys that must not appear in the diff.
 * @returns Changed slice values keyed by slice name.
 */
export function diffTopLevelSlices(
  prevState: Record<string, unknown>,
  nextState: Record<string, unknown>,
  redactKeys?: string[]
): Record<string, unknown>;

/**
 * Creates the Cavetto Redux middleware used by development stores.
 *
 * @param options - Store identity, redaction, history, and callback options.
 * @returns The configured middleware handle.
 */
export function createCavettoReduxMiddleware(options?: CavettoReduxOptions): CavettoReduxMiddleware;

/**
 * Correlates a listener task with the middleware's active task table.
 *
 * @param middlewareHandle - Middleware that owns the task registry.
 * @param task - Partial task metadata to correlate.
 * @returns The correlated task record, or `null` when no match exists.
 */
export function correlateListenerTask(
  middlewareHandle: CavettoReduxMiddleware,
  task: Partial<CavettoListenerTaskRecord>
): CavettoListenerTaskRecord | null;

/**
 * Registers a Redux store with the development runtime state provider.
 *
 * @param store - Redux store to register.
 * @param options - Store identity, redaction, middleware, and provider options.
 * @returns An unregister callback.
 */
export function registerCavettoReduxStore(
  store: EnhancedStore,
  options?: {
    storeId?: string;
    redactKeys?: string[];
    middlewareHandle?: CavettoReduxMiddleware;
    registerProvider?: boolean;
    fields?: Array<{ field_name: string; field_type: string; writable: boolean; redacted: boolean }>;
    onFieldWrite?: (store: EnhancedStore, field: string, value: unknown) => unknown;
  }
): () => void;

/**
 * Creates a host-routed Redux Toolkit base query.
 *
 * @param options - Base URL, port id, and fetch implementation.
 * @returns A base query function returning data and error envelopes.
 */
export function createCavettoBaseQuery(options?: {
  baseUrl?: string;
  portId?: string;
  fetchImpl?: (req: Record<string, unknown>) => Promise<{ data?: unknown; error?: unknown }>;
}): (args: string | Record<string, unknown>) => Promise<{ data?: unknown; error?: unknown; meta?: unknown }>;
