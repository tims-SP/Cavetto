/**
 * Type declarations for the retained Settings Redux JavaScript store.
 *
 * This declaration keeps the settings demo type-checked while its state and
 * middleware behavior live in `store.js` (see `docs/TYPESCRIPT_STYLE.md` §1).
 * Remove this file once the implementation migrates to TypeScript.
 */

/** Serialized settings slice managed by the Settings Redux app. */
export interface SettingsState {
  theme: string;
  endpoint: string;
  env: string;
  retries: number;
  telemetryEnabled: boolean;
  saveState: string;
  saveAttemptCount: number;
  lastError: string | null;
  apiToken: string;
  raceMode: string;
  activeFilter: string;
  latestRequestSeq: number;
  raceWinnerSeq: number;
  raceDroppedStaleCount: number;
  items: string[];
  faultOnFirstSave: boolean;
}

/** Minimal Redux store surface exposed by the Settings app. */
export interface SettingsStore {
  /** Dispatches an action to the settings reducer. */
  dispatch(action: unknown): unknown;
  /** Returns the current `{ settings }` state tree. */
  getState(): { settings: SettingsState };
  /** Subscribes a listener and returns an unsubscribe callback. */
  subscribe(listener: () => void): () => void;
}

/** Middleware that publishes deterministic state snapshots to the host. */
export interface SettingsMiddleware {
  /** Publishes a snapshot after a dispatched action and returns the snapshot. */
  publishSnapshot(state: unknown): unknown;
}

/** Persistence result returned by `saveWithRetry`. */
export interface SaveResult {
  ok: boolean;
  data?: unknown;
  error?: string;
}

/** Test-facing facade for the Settings Redux reference app. */
export interface SettingsReduxApp {
  store: SettingsStore;
  middleware: SettingsMiddleware;
  /**
   * Persists settings with configurable retry behavior.
   *
   * @param isRetry - Whether this invocation represents a retry attempt.
   * @returns The persistence result, including an error message on failure.
   */
  saveWithRetry(isRetry?: boolean): Promise<SaveResult>;
  /**
   * Dispatches two search actions out of order to exercise stale-response handling.
   *
   * @param fastQuery - Query dispatched with the newer sequence number.
   * @param slowQuery - Query dispatched first but resolved last.
   * @returns Both sequence numbers and the resulting settings state.
   */
  dispatchOutOfOrderSearchRace(fastQuery?: string, slowQuery?: string): {
    slowSeq: number;
    fastSeq: number;
    state: SettingsState;
  };
  /** Unregisters the store and middleware from the host bridge. */
  unregisterStore(): void;
}

/**
 * Creates the Settings Redux app, store, and middleware.
 *
 * @param options - Optional store identity and preloaded state overrides.
 * @returns The assembled Settings Redux app facade.
 */
export function createSettingsReduxApp(options?: {
  storeId?: string;
  fetchImpl?: unknown;
  preloadedState?: unknown;
}): SettingsReduxApp;

/**
 * Creates an action that resets the settings slice to its initial state.
 *
 * @returns The reset action.
 */
export function resetAll(): unknown;

/**
 * Creates an action recording a failed settings save.
 *
 * @param reason - Optional failure description.
 * @returns The failure action.
 */
export function saveFailed(reason?: string): unknown;

/**
 * Creates an action marking a settings save as requested.
 *
 * @returns The save-requested action.
 */
export function saveRequested(): unknown;

/**
 * Creates an action marking a settings save as succeeded.
 *
 * @returns The save-succeeded action.
 */
export function saveSucceeded(): unknown;

/**
 * Creates an action carrying a resolved search result.
 *
 * @param payload - Request sequence and result items.
 * @returns The search-resolved action.
 */
export function searchResolved(payload: { requestSeq: number; items: string[] }): unknown;

/**
 * Creates an action marking the start of a search request.
 *
 * @param payload - Query and request metadata.
 * @returns The search-started action.
 */
export function searchStarted(payload: { query: string }): unknown;

/**
 * Creates an action updating the configured endpoint.
 *
 * @param url - Endpoint URL.
 * @returns The endpoint action.
 */
export function setEndpoint(url: string): unknown;

/**
 * Creates an action updating the selected environment.
 *
 * @param env - Environment name.
 * @returns The environment action.
 */
export function setEnv(env: string): unknown;

/**
 * Creates an action toggling the first-save fault injection flag.
 *
 * @param enabled - Whether the next save should fail.
 * @returns The fault-toggle action.
 */
export function setFaultOnFirstSave(enabled: boolean): unknown;

/**
 * Creates an action updating the search race mode.
 *
 * @param mode - Race mode identifier.
 * @returns The race-mode action.
 */
export function setRaceMode(mode: string): unknown;

/**
 * Creates an action updating the save retry count.
 *
 * @param retries - Number of retries to configure.
 * @returns The retry-count action.
 */
export function setRetries(retries: number): unknown;

/**
 * Creates an action toggling telemetry.
 *
 * @param enabled - Whether telemetry is enabled.
 * @returns The telemetry action.
 */
export function setTelemetryEnabled(enabled: boolean): unknown;

/**
 * Creates an action toggling the active theme.
 *
 * @returns The theme-toggle action.
 */
export function toggleTheme(): unknown;

/** Initial state used when resetting or bootstrapping the settings slice. */
export const initialSettingsState: SettingsState;

/** Redux slice definition consumed by the settings reducer. */
export const settingsSlice: unknown;
