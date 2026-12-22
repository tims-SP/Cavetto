import { configureStore, createSlice } from "@reduxjs/toolkit";
import {
  correlateListenerTask,
  createCavettoBaseQuery,
  createCavettoReduxMiddleware,
  registerCavettoReduxStore,
} from "../../packages/cavetto-devtools-redux/index.js";
import { getActiveHostOverride } from "../../shared/scene.js";

export const initialSettingsState = {
  theme: "dark",
  endpoint: "https://api.example.com/v1/settings",
  env: "staging",
  retries: 1,
  telemetryEnabled: true,
  saveState: "idle", // idle | saving | fault | saved
  saveAttemptCount: 0,
  lastError: null,
  apiToken: "sk-live-secret-token-9988",
  raceMode: "guarded", // guarded | racy
  activeFilter: "all",
  latestRequestSeq: 0,
  raceWinnerSeq: 0,
  raceDroppedStaleCount: 0,
  items: ["prefs.theme", "prefs.telemetry", "prefs.retries"],
  faultOnFirstSave: true,
};

export const settingsSlice = createSlice({
  name: "settings",
  initialState: initialSettingsState,
  reducers: {
    toggleTheme(state) {
      state.theme = state.theme === "dark" ? "light" : "dark";
    },
    setEndpoint(state, action) {
      const value = String(action.payload || "");
      if (value !== state.endpoint && state.saveState === "saved") state.saveState = "idle";
      state.endpoint = value;
    },
    setEnv(state, action) {
      const value = String(action.payload || "staging");
      if (value !== state.env && state.saveState === "saved") state.saveState = "idle";
      state.env = value;
    },
    setRetries(state, action) {
      const value = Math.max(0, Number(action.payload ?? 1));
      if (value !== state.retries && state.saveState === "saved") state.saveState = "idle";
      state.retries = value;
    },
    setTelemetryEnabled(state, action) {
      const value = Boolean(action.payload);
      if (value !== state.telemetryEnabled && state.saveState === "saved") state.saveState = "idle";
      state.telemetryEnabled = value;
    },
    setFaultOnFirstSave(state, action) {
      state.faultOnFirstSave = Boolean(action.payload);
    },
    setRaceMode(state, action) {
      state.raceMode = action.payload === "racy" ? "racy" : "guarded";
    },
    saveRequested(state) {
      state.saveState = "saving";
      state.saveAttemptCount += 1;
      state.lastError = null;
    },
    saveSucceeded(state) {
      state.saveState = "saved";
      state.lastError = null;
    },
    saveFailed(state, action) {
      state.saveState = "fault";
      state.lastError = String(action.payload || "Settings save failed");
    },
    searchStarted(state, action) {
      state.latestRequestSeq += 1;
      state.activeFilter = String(action.payload?.query ?? "");
    },
    searchResolved(state, action) {
      const reqSeq = Number(action.payload?.requestSeq ?? 0);
      const items = Array.isArray(action.payload?.items) ? action.payload.items : [];
      if (state.raceMode === "guarded" && reqSeq < state.latestRequestSeq) {
        state.raceDroppedStaleCount += 1;
        return;
      }
      state.raceWinnerSeq = reqSeq;
      state.items = items;
    },
    resetAll() {
      return { ...initialSettingsState };
    },
  },
});

export const {
  toggleTheme,
  setEndpoint,
  setEnv,
  setRetries,
  setTelemetryEnabled,
  setFaultOnFirstSave,
  setRaceMode,
  saveRequested,
  saveSucceeded,
  saveFailed,
  searchStarted,
  searchResolved,
  resetAll,
} = settingsSlice.actions;

export function createSettingsReduxApp(options = {}) {
  const storeId = String(options.storeId || "settingsStore");
  const mw = createCavettoReduxMiddleware({
    storeId,
    redactKeys: ["apiToken"],
    maxHistory: 50,
  });

  const store = configureStore({
    reducer: {
      settings: settingsSlice.reducer,
    },
    middleware: (getDefault) => getDefault({ serializableCheck: false }).concat(mw),
  });

  const baseQuery = createCavettoBaseQuery({
    portId: "settings.api",
    baseUrl: initialSettingsState.endpoint,
    fetchImpl: options.fetchImpl,
  });

  const unregisterStore = registerCavettoReduxStore(store, {
    storeId,
    redactKeys: ["apiToken"],
    middlewareHandle: mw,
    fields: [
      { field_name: "endpoint", field_type: "string", writable: true, redacted: false },
      { field_name: "env", field_type: "string", writable: true, redacted: false },
      { field_name: "retries", field_type: "number", writable: true, redacted: false },
      { field_name: "raceMode", field_type: "string", writable: true, redacted: false },
      { field_name: "faultOnFirstSave", field_type: "boolean", writable: true, redacted: false },
      { field_name: "apiToken", field_type: "string", writable: false, redacted: true },
    ],
    onFieldWrite(s, field, value) {
      if (field === "endpoint") s.dispatch(setEndpoint(value));
      else if (field === "env") s.dispatch(setEnv(value));
      else if (field === "retries") s.dispatch(setRetries(value));
      else if (field === "raceMode") s.dispatch(setRaceMode(value));
      else if (field === "faultOnFirstSave") s.dispatch(setFaultOnFirstSave(value));
      else throw new Error(`Field '${field}' is read-only or unknown`);
      return s.getState().settings[field];
    },
  });

  async function saveWithRetry(isRetry = false) {
    store.dispatch(saveRequested());
    const snap = store.getState().settings;
    const taskId = `save-${snap.saveAttemptCount}`;
    correlateListenerTask(mw, {
      taskId,
      actionType: saveRequested.type,
      phase: "started",
      requestSeq: snap.saveAttemptCount,
      meta: { isRetry, endpoint: snap.endpoint },
    });

    // Respect live host/storage overrides OR deliberate first-save transient fault.
    const storageOverride = getActiveHostOverride("settings.storage");
    if (storageOverride) {
      const behavior = storageOverride.behavior || storageOverride;
      const faultObj = typeof storageOverride.fault === "object" && storageOverride.fault !== null ? storageOverride.fault : null;
      if (faultObj || behavior.fault || behavior.kind === "fault" || behavior.mode === "error") {
        const msg = String(faultObj?.error_message || behavior.message || "Injected storage fault override");
        store.dispatch(saveFailed(msg));
        correlateListenerTask(mw, {
          taskId,
          actionType: saveFailed.type,
          phase: "rejected",
          requestSeq: snap.saveAttemptCount,
          meta: { error: msg, provenance: "storage_override" },
        });
        return { ok: false, error: msg };
      }
    }

    const injectTransient = snap.faultOnFirstSave && snap.saveAttemptCount === 1 && !isRetry;
    if (injectTransient) {
      const msg = "Transient gateway timeout on first save (retry to recover)";
      store.dispatch(saveFailed(msg));
      correlateListenerTask(mw, {
        taskId,
        actionType: saveFailed.type,
        phase: "rejected",
        requestSeq: snap.saveAttemptCount,
        meta: { error: msg },
      });
      return { ok: false, error: msg };
    }

    const res = await baseQuery({
      url: snap.endpoint,
      method: "POST",
      body: {
        env: snap.env,
        retries: snap.retries,
        telemetryEnabled: snap.telemetryEnabled,
      },
    });
    if (res.error) {
      const msg = String(res.error.error || res.error.status || "Gateway error");
      store.dispatch(saveFailed(msg));
      correlateListenerTask(mw, {
        taskId,
        actionType: saveFailed.type,
        phase: "rejected",
        requestSeq: snap.saveAttemptCount,
        meta: { error: msg },
      });
      return { ok: false, error: msg };
    }

    store.dispatch(saveSucceeded());
    correlateListenerTask(mw, {
      taskId,
      actionType: saveSucceeded.type,
      phase: "completed",
      requestSeq: snap.saveAttemptCount,
      meta: { saved: true },
    });
    return { ok: true, data: res.data };
  }

  function dispatchOutOfOrderSearchRace(fastQuery = "fast-fresh", slowQuery = "slow-stale") {
    store.dispatch(searchStarted({ query: slowQuery }));
    const slowSeq = store.getState().settings.latestRequestSeq;
    correlateListenerTask(mw, {
      taskId: `search-${slowSeq}`,
      actionType: searchStarted.type,
      phase: "started",
      requestSeq: slowSeq,
      meta: { query: slowQuery },
    });

    store.dispatch(searchStarted({ query: fastQuery }));
    const fastSeq = store.getState().settings.latestRequestSeq;
    correlateListenerTask(mw, {
      taskId: `search-${fastSeq}`,
      actionType: searchStarted.type,
      phase: "started",
      requestSeq: fastSeq,
      meta: { query: fastQuery },
    });

    // Fast newer request finishes first, slow stale request resolves second!
    store.dispatch(searchResolved({ requestSeq: fastSeq, items: [`result:${fastQuery}`] }));
    correlateListenerTask(mw, {
      taskId: `search-${fastSeq}`,
      actionType: searchResolved.type,
      phase: "completed",
      requestSeq: fastSeq,
      meta: { query: fastQuery },
    });

    store.dispatch(searchResolved({ requestSeq: slowSeq, items: [`result:${slowQuery}`] }));
    const after = store.getState().settings;
    correlateListenerTask(mw, {
      taskId: `search-${slowSeq}`,
      actionType: searchResolved.type,
      phase: after.raceWinnerSeq === slowSeq ? "completed_stale_overwrite" : "stale_dropped",
      requestSeq: slowSeq,
      meta: { query: slowQuery, winnerSeq: after.raceWinnerSeq },
    });

    return { slowSeq, fastSeq, state: after };
  }

  return {
    store,
    middleware: mw,
    saveWithRetry,
    dispatchOutOfOrderSearchRace,
    unregisterStore,
  };
}
