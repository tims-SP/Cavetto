import type { Middleware, EnhancedStore } from "@reduxjs/toolkit";

export interface CavettoReduxOptions {
  storeId?: string;
  redactKeys?: string[];
  maxHistory?: number;
  onEvent?: (entry: CavettoActionRecord, snapshot: CavettoReduxSnapshot) => void;
}

export interface CavettoActionRecord {
  seq: number;
  type: string;
  ts: number;
  payload: unknown;
  changedSlices: Record<string, unknown>;
  stateHash: string;
  observational: boolean;
}

export interface CavettoListenerTaskRecord {
  taskId: string;
  storeId: string;
  actionType: string;
  phase: string;
  requestSeq: number;
  meta: unknown;
  ts: number;
}

export interface CavettoReduxSnapshot {
  storeId: string;
  actionSeq: number;
  stateHash: string;
  recentActions: CavettoActionRecord[];
  activeTasks: CavettoListenerTaskRecord[];
  state: unknown;
}

export type CavettoReduxMiddleware = Middleware & {
  storeId: string;
  getHistory(): CavettoActionRecord[];
  getTasks(): CavettoListenerTaskRecord[];
  publishSnapshot(state: unknown): CavettoReduxSnapshot;
  correlateTask(task: Partial<CavettoListenerTaskRecord>): CavettoListenerTaskRecord;
};

export function redactValue(value: unknown, redactKeys?: string[], depth?: number): unknown;
export function computeStateHash(state: unknown): string;
export function diffTopLevelSlices(
  prevState: Record<string, unknown>,
  nextState: Record<string, unknown>,
  redactKeys?: string[]
): Record<string, unknown>;
export function createCavettoReduxMiddleware(options?: CavettoReduxOptions): CavettoReduxMiddleware;
export function correlateListenerTask(
  middlewareHandle: CavettoReduxMiddleware,
  task: Partial<CavettoListenerTaskRecord>
): CavettoListenerTaskRecord | null;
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
export function createCavettoBaseQuery(options?: {
  baseUrl?: string;
  portId?: string;
  fetchImpl?: (req: Record<string, unknown>) => Promise<{ data?: unknown; error?: unknown }>;
}): (args: string | Record<string, unknown>) => Promise<{ data?: unknown; error?: unknown; meta?: unknown }>;
