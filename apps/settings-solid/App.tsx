// Spec: docs/ui-kit/README.md (CON-UI-KIT, CTR-UIK-ARCH-0.1, CTR-UIK-ADAPT-0.1)
import { createMemo, createSignal, flush as solidFlush, onCleanup, Show } from "solid-js";
import { themes } from "../../packages/ui-kit/tokens.js";
declare global {
  var __cavettoInspectorPublish: ((name: string, state: unknown) => void) | undefined;
  var __cavettoFaultMode: string | undefined;
  var __cavettoCapabilityCall: ((capability: string, op: string, args: Record<string, unknown>) => { status?: string } | undefined) | undefined;
  var __cavettoAppDrive: ((cmd: string, arg?: unknown) => void) | undefined;
}

import {
  Alert,
  Attachment,
  Badge,
  Button,
  ButtonGroup,
  Calendar,
  Card,
  Chart,
  Checkbox,
  DataTable,
  Dialog,
  Field,
  Input,
  Pagination,
  Select,
  Separator,
  Switch,
  Tabs,
  Toast,
  Trace,
  Typography,
} from "../../packages/ui-kit/solid/index.jsx";

type ThemeName = "dark" | "light";

const AUDIT_PAGE_SIZE = 10;

const AUDIT_ROWS = Array.from({ length: 60 }, (_, i: number) => ({
  id: `row-${i + 1}`,
  seq: String(i + 1),
  event: i % 3 === 0 ? "settings.saved" : i % 3 === 1 ? "capability.eval" : "network.egress",
  status: i % 5 === 0 ? "retried" : "ok",
}));

export function auditPage<T>(rows: readonly T[], requestedPage: number): { page: number; totalPages: number; rows: T[] } {
  const totalPages = Math.ceil(rows.length / AUDIT_PAGE_SIZE);
  const page = Math.max(1, Math.min(requestedPage, totalPages));
  const start = (page - 1) * AUDIT_PAGE_SIZE;
  return { page, totalPages, rows: rows.slice(start, start + AUDIT_PAGE_SIZE) };
}

export default function App() {
  const [theme, setTheme] = createSignal<ThemeName>("dark");
  const [activeTab, setActiveTab] = createSignal("settings");
  const [endpoint, setEndpoint] = createSignal("https://api.example.com/v1/settings");
  const [telemetry, setTelemetry] = createSignal(true);
  const [autoRetry, setAutoRetry] = createSignal(true);
  const [saveState, setSaveState] = createSignal("idle"); // idle | fault | saved
  const [retryCount, setRetryCount] = createSignal(0);
  const [dialogOpen, setDialogOpen] = createSignal(false);
  const [selectedEnv, setSelectedEnv] = createSignal("staging");
  const [selectedDay, setSelectedDay] = createSignal(4);
  const [attachmentName, setAttachmentName] = createSignal("");
  const [pickerNotice, setPickerNotice] = createSignal("");
  const [capStatus, setCapStatus] = createSignal("unprobed");
  const [page, setPage] = createSignal(1);
  const [sortAsc, setSortAsc] = createSignal(true);

  function syncInspector(nextState: Record<string, unknown> = {}) {
    globalThis.__cavettoInspectorPublish?.("settings", {
      theme: theme(),
      activeTab: activeTab(),
      endpoint: endpoint(),
      telemetry: telemetry(),
      autoRetry: autoRetry(),
      saveState: saveState(),
      retryCount: retryCount(),
      selectedEnv: selectedEnv(),
      selectedDay: selectedDay(),
      capStatus: capStatus(),
      apiKey: "demo-secret-key-do-not-leak",
      ...nextState,
    });
  }

  function clearSavedOnEdit(changed: boolean): { saveState?: string } {
    if (changed && saveState() === "saved") {
      setSaveState("idle");
      return { saveState: "idle" };
    }
    return {};
  }

  function handleSave(isRetry = false) {
    // Fault-injection & retry demo: first save hits simulated transient fault unless override/retry clears it.
    const injectFirstFault = globalThis.__cavettoFaultMode !== "disabled" && retryCount() === 0 && !isRetry;
    if (injectFirstFault) {
      setSaveState("fault");
      setRetryCount((c) => c + 1);
      solidFlush();
      syncInspector({ saveState: "fault" });
      return;
    }
    setSaveState("saved");
    if (isRetry) setRetryCount((c) => c + 1);
    solidFlush();
    syncInspector({ saveState: "saved" });
  }

  function handlePickAttachment() {
    // The capability probe reports status only. A validated delivery owns the filename.
    let status: string | undefined;
    try {
      status = globalThis.__cavettoCapabilityCall?.("file.picker", "pick", {})?.status;
    } catch {
      status = "error";
    }
    switch (status) {
      case "denied": setPickerNotice("File access was denied."); break;
      case "busy": setPickerNotice("The file picker is busy. Try again."); break;
      case "pending": setPickerNotice("Waiting for a file selection."); break;
      case "cancelled":
      case "canceled": setPickerNotice("File selection cancelled."); break;
      case "error": setPickerNotice("Could not open the file picker."); break;
      case "unsupported":
      case undefined:
        status = "unsupported";
        setPickerNotice("File selection is unavailable on this host.");
        break;
      default:
        status = "unknown";
        setPickerNotice("No file was received.");
    }
    setCapStatus(status);
    solidFlush();
    syncInspector();
  }

  function receiveAttachment(message: unknown): string {
    if (activeTab() !== "settings" || !message || typeof message !== "object" ||
        !("type" in message) || message.type !== "file.drop" ||
        !("name" in message) || typeof message.name !== "string" || !message.name ||
        message.name.length > 255 || message.name === "." || message.name === ".." ||
        /[\/\\:\p{Cc}\p{Cf}]/u.test(message.name) ||
        !("bytes" in message) || !Array.isArray(message.bytes) ||
        !message.bytes.length || message.bytes.length > 64 * 1024 ||
        message.bytes.some(byte => !Number.isInteger(byte) || byte < 0 || byte > 255)) return "false";

    setPickerNotice("");
    setAttachmentName(message.name);
    solidFlush();
    return "true";
  }

  if (Reflect.get(globalThis, "__cavettoReceive") === undefined &&
      Reflect.defineProperty(globalThis, "__cavettoReceive", {
        value:receiveAttachment, configurable:true, writable:true,
      })) {
    onCleanup(() => {
      if (Reflect.get(globalThis, "__cavettoReceive") === receiveAttachment) {
        Reflect.deleteProperty(globalThis, "__cavettoReceive");
      }
    });
  }

  function handleProbeCamera() {
    if (typeof globalThis.__cavettoCapabilityCall === "function") {
      const res = globalThis.__cavettoCapabilityCall("media.camera", "probe", {});
      setCapStatus(res?.status || "unsupported");
    } else {
      setCapStatus("unsupported");
    }
    solidFlush();
    syncInspector();
  }

  globalThis.__cavettoAppDrive = (cmd: string, arg?: unknown) => {
    if (cmd === "tab") setActiveTab(String(arg));
    else if (cmd === "theme") setTheme(arg === "light" ? "light" : "dark");
    else if (cmd === "endpoint") {
      const value = String(arg);
      const edited = clearSavedOnEdit(value !== endpoint());
      setEndpoint(value);
      solidFlush();
      syncInspector({ ...edited, endpoint: value });
      return;
    }
    else if (cmd === "reset_fault") { setSaveState("idle"); setRetryCount(0); }
    solidFlush();
    syncInspector();
  };

  syncInspector();
  const t = createMemo(() => themes[theme()] ?? themes.dark);
  const sortedRows = createMemo(() => (sortAsc() ? AUDIT_ROWS : [...AUDIT_ROWS].reverse()));
  const visibleAudit = createMemo(() => auditPage(sortedRows(), page()));

  return (
    <column
      id="settings-app"
      theme={theme()}
      background={t().background}
      color={t().foreground}
      width="full"
      height="full"
      padding={16}
      gap={12}
    >
      <column id="header-bar" gap={8}>
        <row justify="between" align="center" gap={8}>
          <Typography id="app-title" variant="h2">Cavetto Console</Typography>
          <Badge id="status-badge" theme={theme()} variant={saveState() === "fault" ? "destructive" : "default"}>
            {`status:${saveState()} retries:${retryCount()}`}
          </Badge>
        </row>
        <ButtonGroup id="header-actions" name="Appearance and profile">
          <Button
            id="theme-toggle-btn"
            theme={theme()}
            variant="outline"
            size="sm"
            onClick={() => {
              const next: ThemeName = theme() === "dark" ? "light" : "dark";
              setTheme(next);
              syncInspector({ theme: next });
            }}
          >
            {theme() === "dark" ? "Light Mode" : "Dark Mode"}
          </Button>
          <Button
            id="open-dialog-btn"
            theme={theme()}
            variant="secondary"
            size="sm"
            onClick={() => setDialogOpen(true)}
          >
            Reset Profile
          </Button>
        </ButtonGroup>
      </column>

      <Separator id="header-sep" />

      <Tabs
        id="main-tabs" theme={theme()}
        value={activeTab()}
        onValueChange={(v: string) => { setActiveTab(v); syncInspector({ activeTab: v }); }}
        items={[
          { value: "settings", label: "Settings & Retry" },
          { value: "data", label: "Data & Chart" },
          { value: "capabilities", label: "Capabilities" },
        ]}
      />

      <Show when={activeTab() === "settings"}>
        <row gap={12}>
          <column flex={1} gap={10}>
            <Card id="settings-card" theme={theme()} title="Runtime Endpoint" description="Validated via P0 contract + D4 retry">
              <Field id="endpoint-field" theme={theme()} label="API Endpoint URL">
                <Input
                  id="endpoint-input"
                  theme={theme()}
                  value={endpoint()}
                  placeholder="https://..."
                  onInput={(v: string) => { const edited = clearSavedOnEdit(v !== endpoint()); setEndpoint(v); syncInspector({ ...edited, endpoint: v }); }}
                />
              </Field>
              <row gap={12} align="center">
                <Checkbox
                  id="telemetry-check"
                  theme={theme()}
                  label="Emit Structured Evidence"
                  checked={telemetry()}
                  onCheckedChange={(v: boolean) => { const edited = clearSavedOnEdit(v !== telemetry()); setTelemetry(v); syncInspector({ ...edited, telemetry: v }); }}
                />
                <Switch
                  id="auto-retry-switch"
                  theme={theme()}
                  label="Auto Retry"
                  checked={autoRetry()}
                  onCheckedChange={(v: boolean) => { const edited = clearSavedOnEdit(v !== autoRetry()); setAutoRetry(v); syncInspector({ ...edited, autoRetry: v }); }}
                />
              </row>
              <row gap={8} align="center">
                <Select
                  id="env-select"
                  theme={theme()}
                  value={selectedEnv()}
                  options={[
                    { value: "staging", label: "Staging" },
                    { value: "production", label: "Production" },
                  ]}
                  onValueChange={(v: string) => { const edited = clearSavedOnEdit(v !== selectedEnv()); setSelectedEnv(v); syncInspector({ ...edited, selectedEnv: v }); }}
                />
                <Attachment
                  id="attach-file-btn"
                  theme={theme()}
                  label="Attach Config"
                  fileName={attachmentName()}
                  onPick={handlePickAttachment}
                />
              </row>
              <Show when={pickerNotice()}>
                <label id="attachment-status" color={t().mutedForeground}>{pickerNotice()}</label>
              </Show>
              <Show when={saveState() === "fault"}>
                <Alert id="save-fault-alert" theme={theme()} variant="destructive" title="Transient Save Failure">
                  <label id="fault-msg">Temporary I/O timeout — click Retry Save to recover.</label>
                </Alert>
              </Show>
              <row gap={8}>
                <Button id="save-settings-btn" theme={theme()} onClick={() => handleSave(false)}>
                  Save Settings
                </Button>
                <Show when={saveState() === "fault"}>
                  <Button id="retry-save-btn" theme={theme()} variant="destructive" onClick={() => handleSave(true)}>
                    Retry Save
                  </Button>
                </Show>
              </row>
            </Card>
          </column>
          <Card id="schedule-card" theme={theme()} title="Maintenance Window">
            <Calendar
              id="schedule-calendar"
              theme={theme()}
              selectedDay={selectedDay()}
              onSelectDay={(d: number) => { setSelectedDay(d); syncInspector({ selectedDay: d }); }}
            />
          </Card>
        </row>
      </Show>

      <Show when={activeTab() === "data"}>
        <row gap={12}>
          <column flex={1} gap={8}>
            <DataTable
              id="audit-table" name="Audit records" theme={theme()}
              columns={[
                { key: "seq", header: "#" },
                { key: "event", header: "Event" },
                { key: "status", header: "Outcome" },
              ]}
              rows={visibleAudit().rows}
              onSort={() => setSortAsc((a) => !a)}
            />
            <Show when={visibleAudit().totalPages === 0}>
              <label id="audit-empty">No audit records</label>
            </Show>
            <Pagination id="audit-pagination" theme={theme()} page={visibleAudit().page}
              totalPages={visibleAudit().totalPages} onPageChange={setPage} />
          </column>
          <column width={260} gap={8}>
            <Card id="chart-card" theme={theme()} title="Frame & JSI Latency">
              <Chart id="latency-chart" values={[22, 48, 35, 82, 54]} />
            </Card>
            <Trace
              id="trace-panel"
              spans={[
                { name: "ui.act", status: "complete" },
                { name: "scene.commit", status: "complete" },
              ]}
            />
          </column>
        </row>
      </Show>

      <Show when={activeTab() === "capabilities"}>
        <Card id="cap-card" theme={theme()} title="Host Capability & Permission Probes">
          <label id="cap-status-label">{`Capability Probe Status: ${capStatus()}`}</label>
          <row gap={8}>
            <Button id="probe-camera-btn" theme={theme()} variant="outline" onClick={handleProbeCamera}>
              Probe Linux Camera (Honest Unsupported)
            </Button>
            <Button id="pick-file-cap-btn" theme={theme()} variant="secondary" onClick={handlePickAttachment}>
              Invoke File Picker Capability
            </Button>
          </row>
        </Card>
      </Show>

      <Show when={saveState() === "saved"}>
        <Toast id="saved-toast" theme={theme()} open={true} title="Settings Saved" description={`Endpoint ${endpoint()} committed.`} />
      </Show>

      <Dialog
        id="confirm-dialog" theme={theme()}
        open={dialogOpen()}
        onOpenChange={setDialogOpen}
        title="Confirm Profile Reset"
        description="Reset transient retry counter and restore default staging state."
      >
        <row gap={8}>
          <Button
            id="dialog-confirm-btn"
            theme={theme()}
            variant="destructive"
            onClick={() => {
              setSaveState("idle");
              setRetryCount(0);
              setSelectedEnv("staging");
              setDialogOpen(false);
              syncInspector({ saveState: "idle", retryCount: 0, selectedEnv: "staging" });
            }}
          >
            Confirm Reset
          </Button>
          <Button id="dialog-cancel-btn" theme={theme()} variant="outline" onClick={() => setDialogOpen(false)}>
            Cancel
          </Button>
        </row>
      </Dialog>
    </column>
  );
}
