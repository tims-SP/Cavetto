// Spec: docs/specs/evidence-replay-and-testing.md (CON-REPLAY-COVERAGE, CTR-REPLAY-0.1, CTR-COVERAGE-0.1)
import {
  getActiveHostOverride,
  registerDebugProvider,
  registerDebugStore,
} from "../../shared/scene.js";

const DEFAULT_REDACT_PATTERNS = [
  "token",
  "secret",
  "password",
  "apikey",
  "api_key",
  "authorization",
  "cookie",
  "credential",
];

function isSensitiveKey(key, extraPatterns = []) {
  const lower = String(key || "").toLowerCase();
  if (DEFAULT_REDACT_PATTERNS.some((p) => lower.includes(p))) return true;
  return extraPatterns.some((p) => lower.includes(String(p).toLowerCase()));
}

export function redactValue(value, redactKeys = [], depth = 0) {
  if (depth > 6) return "[MAX_DEPTH]";
  if (value === null || value === undefined) return value;
  if (typeof value === "string") {
    return value.length > 256 ? `${value.slice(0, 256)}…[len:${value.length}]` : value;
  }
  if (typeof value !== "object") return value;
  if (Array.isArray(value)) {
    const capped = value.slice(0, 32).map((item) => redactValue(item, redactKeys, depth + 1));
    if (value.length > 32) capped.push(`[+${value.length - 32} more]`);
    return capped;
  }
  const out = {};
  const entries = Object.entries(value);
  for (let i = 0; i < Math.min(entries.length, 40); i++) {
    const [k, v] = entries[i];
    out[k] = isSensitiveKey(k, redactKeys)
      ? "[REDACTED]"
      : redactValue(v, redactKeys, depth + 1);
  }
  if (entries.length > 40) {
    out.__truncatedKeys = entries.length - 40;
  }
  return out;
}

export function computeStateHash(state) {
  const json = JSON.stringify(redactValue(state)) || "";
  let h1 = 0x811c9dc5;
  let h2 = 0x9e3779b9;
  for (let i = 0; i < json.length; i++) {
    const c = json.charCodeAt(i);
    h1 ^= c;
    h1 = Math.imul(h1, 0x01000193);
    h2 = Math.imul(h2 ^ c, 0x85ebca6b);
  }
  return (
    (h1 >>> 0).toString(16).padStart(8, "0") +
    (h2 >>> 0).toString(16).padStart(8, "0")
  );
}

export function diffTopLevelSlices(prevState, nextState, redactKeys = []) {
  if (!prevState || typeof prevState !== "object" || !nextState || typeof nextState !== "object") {
    return {};
  }
  const keys = new Set([...Object.keys(prevState), ...Object.keys(nextState)]);
  const changed = {};
  for (const k of keys) {
    if (prevState[k] !== nextState[k]) {
      changed[k] = isSensitiveKey(k, redactKeys)
        ? "[REDACTED]"
        : redactValue(nextState[k], redactKeys, 1);
    }
  }
  return changed;
}

export function createCavettoReduxMiddleware(options = {}) {
  const storeId = String(options.storeId || "default");
  const redactKeys = Array.isArray(options.redactKeys) ? options.redactKeys : [];
  const maxHistory = Number(options.maxHistory || 50);
  const history = [];
  const listenerTasks = new Map();
  let actionSeq = 0;

  function publishSnapshot(state) {
    const redacted = redactValue(state, redactKeys);
    const snapshot = {
      storeId,
      actionSeq,
      stateHash: computeStateHash(state),
      recentActions: history.slice(-12),
      activeTasks: Array.from(listenerTasks.values()).slice(-16),
      state: redacted,
    };
    if (typeof globalThis.__cavettoInspectorPublish === "function") {
      globalThis.__cavettoInspectorPublish(`redux:${storeId}`, snapshot);
    }
    return snapshot;
  }

  const middleware = (storeApi) => (next) => (action) => {
    const prevState = storeApi.getState();
    const result = next(action);
    const nextState = storeApi.getState();
    actionSeq += 1;

    const entry = {
      seq: actionSeq,
      type: String(action?.type || "unknown"),
      ts: Date.now(),
      payload: redactValue(action?.payload, redactKeys),
      changedSlices: diffTopLevelSlices(prevState, nextState, redactKeys),
      stateHash: computeStateHash(nextState),
      observational: Boolean(globalThis.__cavettoReplayMode),
    };
    history.push(entry);
    while (history.length > maxHistory) {
      history.shift();
    }

    const snapshot = publishSnapshot(nextState);
    if (typeof options.onEvent === "function") {
      options.onEvent(entry, snapshot);
    }
    return result;
  };

  middleware.storeId = storeId;
  middleware.getHistory = () => history.slice();
  middleware.getTasks = () => Array.from(listenerTasks.values());
  middleware.publishSnapshot = publishSnapshot;
  middleware.correlateTask = (task) => {
    const id = String(task?.taskId || `task-${listenerTasks.size + 1}`);
    const rec = {
      taskId: id,
      storeId,
      actionType: String(task?.actionType || "listener"),
      phase: String(task?.phase || "started"),
      requestSeq: Number(task?.requestSeq || 0),
      meta: redactValue(task?.meta || {}, redactKeys),
      ts: Date.now(),
    };
    listenerTasks.set(id, rec);
    if (listenerTasks.size > maxHistory) {
      const oldestKey = listenerTasks.keys().next().value;
      if (oldestKey !== undefined) listenerTasks.delete(oldestKey);
    }
    return rec;
  };

  return middleware;
}

export function correlateListenerTask(middlewareHandle, task) {
  if (!middlewareHandle || typeof middlewareHandle.correlateTask !== "function") {
    return null;
  }
  return middlewareHandle.correlateTask(task);
}

export function registerCavettoReduxStore(store, options = {}) {
  const storeId = String(options.storeId || "default");
  const redactKeys = Array.isArray(options.redactKeys) ? options.redactKeys : [];
  const mh = options.middlewareHandle || null;

  registerDebugStore(storeId, {
    dispatch(action) {
      return store.dispatch(action);
    },
    getState() {
      return redactValue(store.getState(), redactKeys);
    },
  });

  if (options.registerProvider !== false) {
    registerDebugProvider(`redux:${storeId}`, {
      fields() {
        return Array.isArray(options.fields) ? options.fields : [];
      },
      read() {
        const st = store.getState();
        return {
          storeId,
          stateHash: computeStateHash(st),
          state: redactValue(st, redactKeys),
          recentActions: mh ? mh.getHistory().slice(-8) : [],
          tasks: mh ? mh.getTasks().slice(-8) : [],
        };
      },
      write: typeof options.onFieldWrite === "function"
        ? (field, value) => options.onFieldWrite(store, field, value)
        : undefined,
    });
  }

  mh?.publishSnapshot?.(store.getState());
  return () => {
    registerDebugStore(storeId, {});
  };
}

export function createCavettoBaseQuery(options = {}) {
  const baseUrl = String(options.baseUrl || "https://api.example.com");
  const portId = String(options.portId || "network.api");

  return async function cavettoBaseQuery(args) {
    const reqSpec = typeof args === "string" ? { url: args, method: "GET" } : { ...(args || {}) };
    const fullUrl = String(reqSpec.url || "").startsWith("http")
      ? reqSpec.url
      : `${baseUrl.replace(/\/$/, "")}/${String(reqSpec.url || "").replace(/^\//, "")}`;

    // 1. Check active runtime intervention override (stub / fake / mock / fault injection).
    const override = getActiveHostOverride(portId) || getActiveHostOverride("network");
    if (override) {
      const behavior = override.behavior || override;
      const faultObj = typeof override.fault === "object" && override.fault !== null ? override.fault : null;
      if (faultObj || behavior.fault || behavior.kind === "fault" || behavior.mode === "error") {
        return {
          error: {
            status: Number(behavior.status || 503),
            error: String(faultObj?.error_message || behavior.message || "Injected host fault via Cavetto Intervention"),
            provenance: "intervention_override",
          },
        };
      }
      const stubResp = behavior.response !== undefined ? behavior.response : (override.stub_response !== undefined ? override.stub_response : behavior.data);
      if (stubResp !== undefined) {
        return {
          data: stubResp,
          meta: { provenance: "intervention_override", overrideId: override.override_id || portId },
        };
      }
    }

    // 2. Replay isolation: block live network egress during deterministic replay.
    if (globalThis.__cavettoReplayMode) {
      return {
        error: {
          status: 499,
          error: "REPLAY_NETWORK_BLOCKED: live network egress forbidden during replay without stub",
        },
      };
    }

    // 3. Use host Network Gateway bridge if installed, otherwise caller fetchImpl or local simulated response.
    if (typeof globalThis.__cavettoNetworkRequest === "function") {
      try {
        const res = await globalThis.__cavettoNetworkRequest({
          url: fullUrl,
          method: reqSpec.method || "GET",
          body: reqSpec.body ?? null,
          portId,
        });
        if (res && res.error) return { error: res.error };
        return { data: res?.data ?? res };
      } catch (err) {
        return { error: { status: 500, error: String(err?.message || err) } };
      }
    }

    if (typeof options.fetchImpl === "function") {
      return options.fetchImpl({ ...reqSpec, url: fullUrl });
    }

    return {
      data: {
        ok: true,
        url: fullUrl,
        method: reqSpec.method || "GET",
        echo: reqSpec.body ?? null,
      },
    };
  };
}
