import React, { useState } from "react";
import { mountReact } from "../../renderers/react.js";
import { flush, resetScene } from "../../shared/scene.js";

if (typeof globalThis.queueMicrotask !== "function") {
  globalThis.queueMicrotask = (fn) => Promise.resolve().then(fn);
}
import { themes } from "../../packages/ui-kit/tokens.js";
import {
  Alert, Attachment, Badge, Button, ButtonGroup, Calendar, Card, Chart,
  Checkbox, DataTable, Dialog, Field, Input, Pagination, Select, Separator,
  Switch, Tabs, Toast, Trace, Typography,
} from "../../packages/ui-kit/react/index.js";

const el = React.createElement;
const AUDIT_ROWS = Array.from({ length: 60 }, (_, i) => ({
  id: `row-${i + 1}`, seq: String(i + 1),
  event: i % 3 === 0 ? "settings.saved" : i % 3 === 1 ? "capability.eval" : "network.egress",
  status: i % 5 === 0 ? "retried" : "ok",
}));

function App() {
  const [theme, setTheme] = useState("dark");
  const [activeTab, setActiveTab] = useState("settings");
  const [endpoint, setEndpoint] = useState("https://api.example.com/v1/settings");
  const [telemetry, setTelemetry] = useState(true);
  const [autoRetry, setAutoRetry] = useState(true);
  const [saveState, setSaveState] = useState("idle");
  const [retryCount, setRetryCount] = useState(0);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [selectedEnv, setSelectedEnv] = useState("staging");
  const [selectedDay, setSelectedDay] = useState(4);
  const [attachmentName, setAttachmentName] = useState("");
  const [capStatus, setCapStatus] = useState("unprobed");
  const [page, setPage] = useState(1);
  const [sortAsc, setSortAsc] = useState(true);

  const syncInspector = (extra = {}) => {
    globalThis.__cavettoInspectorPublish?.("settings", {
      theme, activeTab, endpoint, telemetry, autoRetry, saveState,
      retryCount, selectedEnv, selectedDay, capStatus,
      apiKey: "demo-secret-key-do-not-leak",
      ...extra,
    });
  };

  const handleSave = (isRetry = false) => {
    if (globalThis.__cavettoFaultMode !== "disabled" && retryCount === 0 && !isRetry) {
      setSaveState("fault");
      setRetryCount((c) => c + 1);
      syncInspector({ saveState: "fault", retryCount: retryCount + 1 });
      return;
    }
    setSaveState("saved");
    if (isRetry) setRetryCount((c) => c + 1);
    syncInspector({ saveState: "saved" });
  };

  const handlePickAttachment = () => {
    if (typeof globalThis.__cavettoCapabilityCall === "function") {
      const res = globalThis.__cavettoCapabilityCall("file.picker", "pick", {});
      setCapStatus(res?.status || "invoked");
    }
    setAttachmentName("config-backup.json");
    syncInspector({ attachmentName: "config-backup.json" });
  };

  const handleProbeCamera = () => {
    if (typeof globalThis.__cavettoCapabilityCall === "function") {
      const res = globalThis.__cavettoCapabilityCall("media.camera", "probe", {});
      setCapStatus(res?.status || "unsupported");
    } else {
      setCapStatus("unsupported");
    }
    syncInspector();
  };

  globalThis.__cavettoAppDrive = (cmd, arg) => {
    if (cmd === "tab") setActiveTab(arg);
    else if (cmd === "theme") setTheme(arg);
    else if (cmd === "endpoint") setEndpoint(String(arg));
    else if (cmd === "reset_fault") { setSaveState("idle"); setRetryCount(0); }
    syncInspector();
  };

  React.useEffect(() => {
    syncInspector();
  }, []);

  const t = themes[theme] || themes.dark;
  const sortedRows = sortAsc ? AUDIT_ROWS : [...AUDIT_ROWS].reverse();
  return el("column", { id: "settings-app", theme, background: t.background, color: t.foreground, width: "full", height: "full", padding: 16, gap: 12 },
    el("row", { id: "header-bar", justify: "between", align: "center", gap: 8 },
      el("column", { gap: 2 },
        el(Typography, { id: "app-title", variant: "h2" }, "Cavetto Settings & Capability Console (React)"),
        el(Badge, { id: "status-badge", theme, variant: saveState === "fault" ? "destructive" : "default" }, `status:${saveState} retries:${retryCount}`)
      ),
      el(ButtonGroup, { id: "header-actions" },
        el(Button, { id: "theme-toggle-btn", theme, variant: "outline", size: "sm", onClick: () => { const next = theme === "dark" ? "light" : "dark"; setTheme(next); syncInspector({ theme: next }); } }, theme === "dark" ? "Light Mode" : "Dark Mode"),
        el(Button, { id: "open-dialog-btn", theme, variant: "secondary", size: "sm", onClick: () => setDialogOpen(true) }, "Reset Profile")
      )
    ),
    el(Separator, { id: "header-sep" }),
    el(Tabs, { id: "main-tabs", value: activeTab, onValueChange: (v) => { setActiveTab(v); syncInspector({ activeTab: v }); }, items: [
      { value: "settings", label: "Settings & Retry" },
      { value: "data", label: "Data & Chart" },
      { value: "capabilities", label: "Capabilities" },
    ] }),
    activeTab === "settings" ? el("row", { gap: 12 },
      el("column", { flex: 1, gap: 10 },
        el(Card, { id: "settings-card", theme, title: "Runtime Endpoint", description: "Validated via P0 contract + D4 retry" },
          el(Field, { id: "endpoint-field", label: "API Endpoint URL" }, el(Input, { id: "endpoint-input", value: endpoint, placeholder: "https://...", onInput: (v) => { setEndpoint(v); syncInspector({ endpoint: v }); } })),
          el("row", { gap: 12, align: "center" },
            el(Checkbox, { id: "telemetry-check", label: "Emit Structured Evidence", checked: telemetry, onCheckedChange: (v) => { setTelemetry(v); syncInspector({ telemetry: v }); } }),
            el(Switch, { id: "auto-retry-switch", label: "Auto Retry", checked: autoRetry, onCheckedChange: (v) => { setAutoRetry(v); syncInspector({ autoRetry: v }); } })
          ),
          el("row", { gap: 8, align: "center" },
            el(Select, { id: "env-select", value: selectedEnv, options: [{ value: "staging", label: "Staging" }, { value: "production", label: "Production" }], onValueChange: (v) => { setSelectedEnv(v); syncInspector({ selectedEnv: v }); } }),
            el(Attachment, { id: "attach-file-btn", label: "Attach Config", fileName: attachmentName, onPick: handlePickAttachment })
          ),
          saveState === "fault" ? el(Alert, { id: "save-fault-alert", variant: "destructive", title: "Transient Save Failure" }, el("label", { id: "fault-msg" }, "Temporary I/O timeout — click Retry Save to recover.")) : null,
          el("row", { gap: 8 },
            el(Button, { id: "save-settings-btn", theme, onClick: () => handleSave(false) }, "Save Settings"),
            saveState === "fault" ? el(Button, { id: "retry-save-btn", theme, variant: "destructive", onClick: () => handleSave(true) }, "Retry Save") : null
          )
        )
      ),
      el("column", { width: 260, gap: 10 }, el(Card, { id: "schedule-card", theme, title: "Maintenance Window" }, el(Calendar, { id: "schedule-calendar", selectedDay, onSelectDay: (d) => { setSelectedDay(d); syncInspector({ selectedDay: d }); } })))
    ) : activeTab === "data" ? el("row", { gap: 12 },
      el("column", { flex: 1, gap: 8 }, el(DataTable, { id: "audit-table", columns: [{ key: "seq", header: "#" }, { key: "event", header: "Event" }, { key: "status", header: "Outcome" }], rows: sortedRows, onSort: () => setSortAsc((x) => !x) }), el(Pagination, { id: "audit-pagination", page, totalPages: 6, onPageChange: setPage })),
      el("column", { width: 260, gap: 8 }, el(Card, { id: "chart-card", theme, title: "Frame & JSI Latency" }, el(Chart, { id: "latency-chart", values: [22, 48, 35, 82, 54] })), el(Trace, { id: "trace-panel", spans: [{ name: "ui.act", status: "complete" }, { name: "scene.commit", status: "complete" }] }))
    ) : el(Card, { id: "cap-card", theme, title: "Host Capability & Permission Probes" },
      el("label", { id: "cap-status-label" }, `Capability Probe Status: ${capStatus}`),
      el("row", { gap: 8 },
        el(Button, { id: "probe-camera-btn", theme, variant: "outline", onClick: handleProbeCamera }, "Probe Linux Camera (Honest Unsupported)"),
        el(Button, { id: "pick-file-cap-btn", theme, variant: "secondary", onClick: handlePickAttachment }, "Invoke File Picker Capability")
      )
    ),
    saveState === "saved" ? el(Toast, { id: "saved-toast", open: true, title: "Settings Saved", description: `Endpoint ${endpoint} committed.` }) : null,
    el(Dialog, { id: "confirm-dialog", open: dialogOpen, onOpenChange: setDialogOpen, title: "Confirm Profile Reset", description: "Reset transient retry counter and restore default staging state." },
      el("row", { gap: 8 },
        el(Button, { id: "dialog-confirm-btn", variant: "destructive", onClick: () => { setSaveState("idle"); setRetryCount(0); setDialogOpen(false); syncInspector({ saveState: "idle", retryCount: 0 }); } }, "Confirm Reset"),
        el(Button, { id: "dialog-cancel-btn", variant: "outline", onClick: () => setDialogOpen(false) }, "Cancel")
      )
    )
  );
}

const root = resetScene();
const mounted = mountReact(el(App), root);
flush();
globalThis.__cavettoTick = () => {
  mounted.flush();
  return flush();
};
