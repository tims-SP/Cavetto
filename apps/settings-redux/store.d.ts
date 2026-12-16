/**
 * 类型声明：供 TypeScript 测试与工具检查必要保留的 store.js（见 docs/TYPESCRIPT_STYLE.md §1）。
 * 迁移到 store.ts 后删除本文件。
 */
export interface SettingsState {
  theme: string;
  env: string;
  retries: number;
  latestRequestSeq: number;
  raceWinnerSeq: number;
  endpoint: string;
}

export interface SettingsStore {
  dispatch(action: unknown): unknown;
  getState(): { settings: SettingsState };
  subscribe(listener: () => void): () => void;
}

export interface SettingsReduxApp {
  store: SettingsStore;
  unregisterStore(): void;
}

export function createSettingsReduxApp(options?: {
  storeId?: string;
  fetchImpl?: unknown;
  preloadedState?: unknown;
}): SettingsReduxApp;

export function resetAll(): unknown;
export function saveFailed(reason?: string): unknown;
export function saveRequested(): unknown;
export function saveSucceeded(): unknown;
export function searchResolved(payload: { requestSeq: number; items: string[] }): unknown;
export function searchStarted(payload: { query: string }): unknown;
export function setEndpoint(url: string): unknown;
export function setEnv(env: string): unknown;
export function setRaceMode(mode: string): unknown;
export function setRetries(retries: number): unknown;
export function toggleTheme(): unknown;

export const initialSettingsState: Record<string, unknown>;
export const settingsSlice: unknown;
