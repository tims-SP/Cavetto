// Spec: docs/specs/evidence-replay-and-testing.md (CON-REPLAY-COVERAGE, CTR-REPLAY-0.1, CTR-COVERAGE-0.1)
import { createSignal, onCleanup, Show } from "solid-js";
import { themes } from "../../packages/ui-kit/tokens.js";
import {
  Alert,
  Badge,
  Button,
  Card,
  Field,
  Input,
  Select,
  Separator,
  Switch,
  Toast,
  Typography,
} from "../../packages/ui-kit/solid/index.jsx";
import { registerDebugProvider, registerHmrBoundary } from "../../shared/scene.js";
import {
  createSettingsReduxApp,
  resetAll,
  setEndpoint,
  setEnv,
  setRaceMode,
  setRetries,
  setTelemetryEnabled,
  toggleTheme,
} from "./store.js";

declare global {
  var __cavettoTick: (() => unknown) | undefined;
}

const reduxApp = createSettingsReduxApp({ storeId: "settingsStore" });
let _hmrBannerVersion = 1;

export default function App() {
  const [snap, setSnap] = createSignal(reduxApp.store.getState().settings);
  const [hmrVersion, setHmrVersion] = createSignal(_hmrBannerVersion);

  const unsub = reduxApp.store.subscribe(() => {
    setSnap(reduxApp.store.getState().settings);
    reduxApp.middleware.publishSnapshot(reduxApp.store.getState());
    globalThis.__cavettoTick?.();
  });
  onCleanup(unsub);

  registerDebugProvider("settings.redux.runtime", {
    fields() {
      return [
        { field_name: "endpoint", field_type: "string", writable: true, redacted: false },
        { field_name: "env", field_type: "string", writable: true, redacted: false },
        { field_name: "retries", field_type: "number", writable: true, redacted: false },
        { field_name: "raceMode", field_type: "string", writable: true, redacted: false },
        { field_name: "hmrVersion", field_type: "number", writable: false, redacted: false },
        { field_name: "apiToken", field_type: "string", writable: false, redacted: true },
      ];
    },
    read() {
      return {
        ...reduxApp.store.getState().settings,
        apiToken: "[REDACTED]",
        hmrVersion: hmrVersion(),
      };
    },
    write(field: string, value: unknown) {
      if (field === "endpoint" && typeof value === "string") reduxApp.store.dispatch(setEndpoint(value));
      else if (field === "env" && typeof value === "string") reduxApp.store.dispatch(setEnv(value));
      else if (field === "retries" && typeof value === "number") reduxApp.store.dispatch(setRetries(value));
      else if (field === "raceMode" && typeof value === "string") reduxApp.store.dispatch(setRaceMode(value));
      else throw new Error(`Field '${field}' is read-only or unknown`);
      return reduxApp.store.getState().settings[field as "endpoint" | "env" | "retries" | "raceMode"];
    },
  });

  registerHmrBoundary("apps/settings-redux/App.tsx", {
    statePolicy: "preserve",
    accept() {
      _hmrBannerVersion += 1;
      setHmrVersion(_hmrBannerVersion);
      return { hmrVersion: _hmrBannerVersion, preservedState: snap().saveState };
    },
  });

  const palette = () => (snap().theme === "light" ? themes.light : themes.dark);

  return (
    <column id="settings-redux-root" padding={16} gap={12} background={palette().background}>
      <row id="header-bar" gap={12} align="center">
        <Typography id="app-title" variant="h2">
          {`Cavetto Settings (Redux Toolkit v${hmrVersion()})`}
        </Typography>
        <Badge id="save-state-badge" variant={snap().saveState === "fault" ? "destructive" : "default"}>
          {`save:${snap().saveState}`}
        </Badge>
        <Badge id="race-mode-badge" variant={snap().raceMode === "racy" ? "destructive" : "secondary"}>
          {`race:${snap().raceMode}`}
        </Badge>
        <Button id="theme-toggle-btn" theme={snap().theme} onClick={() => reduxApp.store.dispatch(toggleTheme())}>
          {snap().theme === "dark" ? "Light Mode" : "Dark Mode"}
        </Button>
      </row>

      <Separator />

      <Show when={snap().saveState === "fault"}>
        <Alert id="fault-alert" variant="destructive" title="Save Fault Detected">
          {snap().lastError || "Transient gateway fault occurred."}
        </Alert>
      </Show>

      <row gap={12}>
        <column flex={1} gap={10}>
          <Card id="redux-settings-card" theme={snap().theme} title="RTK Gateway Settings">
            <Field id="endpoint-field" label="Network Gateway Endpoint">
              <Input
                id="endpoint-input"
                value={snap().endpoint}
                onInput={(value: string) => reduxApp.store.dispatch(setEndpoint(value))}
              />
            </Field>
            <Field id="env-field" label="Environment">
              <Select
                id="env-select"
                value={snap().env}
                options={["staging", "canary", "production"]}
                onChange={(v: string) => reduxApp.store.dispatch(setEnv(v))}
              />
            </Field>
            <Switch
              id="telemetry-switch"
              checked={snap().telemetryEnabled}
              label="Capture Boundary Telemetry"
              onCheckedChange={(v: boolean) => reduxApp.store.dispatch(setTelemetryEnabled(v))}
            />
            <label id="retries-label">{`Retries: ${snap().retries} | Attempts: ${snap().saveAttemptCount}`}</label>
            <row gap={8}>
              <Button
                id="retries-inc-btn"
                variant="secondary"
                onClick={() => reduxApp.store.dispatch(setRetries(snap().retries + 1))}
              >
                + Retry Budget
              </Button>
              <Button id="save-btn" onClick={() => void reduxApp.saveWithRetry(false)}>
                Save Settings
              </Button>
              <Show when={snap().saveState === "fault"}>
                <Button id="retry-save-btn" variant="destructive" onClick={() => void reduxApp.saveWithRetry(true)}>
                  Retry Save
                </Button>
              </Show>
              <Button id="reset-btn" variant="outline" onClick={() => reduxApp.store.dispatch(resetAll())}>
                Reset
              </Button>
            </row>
          </Card>
        </column>

        <column width={340} gap={10}>
          <Card id="async-race-card" theme={snap().theme} title="Async Response-Order Race Lab">
            <label id="race-status-label">
              {`WinnerSeq=${snap().raceWinnerSeq} Latest=${snap().latestRequestSeq} StaleDropped=${snap().raceDroppedStaleCount}`}
            </label>
            <label id="race-items-label">{`Items: ${snap().items.join(", ")}`}</label>
            <row gap={8}>
              <Button
                id="race-mode-btn"
                variant="outline"
                onClick={() => reduxApp.store.dispatch(setRaceMode(snap().raceMode === "guarded" ? "racy" : "guarded"))}
              >
                {`Mode: ${snap().raceMode}`}
              </Button>
              <Button
                id="trigger-race-btn"
                variant="secondary"
                onClick={() => reduxApp.dispatchOutOfOrderSearchRace("fast-fresh", "slow-stale")}
              >
                Trigger Out-of-Order Race
              </Button>
            </row>
          </Card>
        </column>
      </row>

      <Show when={snap().saveState === "saved"}>
        <Toast id="saved-toast" open={true} title="RTK Settings Committed" description={`Endpoint ${snap().endpoint} saved.`} />
      </Show>
    </column>
  );
}
