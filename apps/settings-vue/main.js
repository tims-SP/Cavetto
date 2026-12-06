import { h, ref } from "vue";
import { createApp } from "../../renderers/vue.js";
import { flush, resetScene } from "../../shared/scene.js";

if (typeof globalThis.queueMicrotask !== "function") {
  globalThis.queueMicrotask = (fn) => Promise.resolve().then(fn);
}
import { themes } from "../../packages/ui-kit/tokens.js";
import {
  Alert, Attachment, Badge, Button, ButtonGroup, Calendar, Card, Chart,
  Checkbox, DataTable, Dialog, Field, Input, Pagination, Select, Separator,
  Switch, Tabs, Toast, Trace, Typography,
} from "../../packages/ui-kit/vue/index.js";

const AUDIT_ROWS = Array.from({ length: 60 }, (_, i) => ({
  id: `row-${i + 1}`, seq: String(i + 1),
  event: i % 3 === 0 ? "settings.saved" : i % 3 === 1 ? "capability.eval" : "network.egress",
  status: i % 5 === 0 ? "retried" : "ok",
}));

const App = {
  setup() {
    const theme = ref("dark");
    const activeTab = ref("settings");
    const endpoint = ref("https://api.example.com/v1/settings");
    const telemetry = ref(true);
    const autoRetry = ref(true);
    const saveState = ref("idle");
    const retryCount = ref(0);
    const dialogOpen = ref(false);
    const selectedEnv = ref("staging");
    const selectedDay = ref(4);
    const attachmentName = ref("");
    const capStatus = ref("unprobed");
    const page = ref(1);
    const sortAsc = ref(true);

    const syncInspector = (extra = {}) => {
      globalThis.__cavettoInspectorPublish?.("settings", {
        theme: theme.value,
        activeTab: activeTab.value,
        endpoint: endpoint.value,
        telemetry: telemetry.value,
        autoRetry: autoRetry.value,
        saveState: saveState.value,
        retryCount: retryCount.value,
        selectedEnv: selectedEnv.value,
        selectedDay: selectedDay.value,
        capStatus: capStatus.value,
        apiKey: "demo-secret-key-do-not-leak",
        ...extra,
      });
    };

    const handleSave = (isRetry = false) => {
      if (globalThis.__cavettoFaultMode !== "disabled" && retryCount.value === 0 && !isRetry) {
        saveState.value = "fault";
        retryCount.value += 1;
        syncInspector();
        return;
      }
      saveState.value = "saved";
      if (isRetry) retryCount.value += 1;
      syncInspector();
    };

    const handlePickAttachment = () => {
      if (typeof globalThis.__cavettoCapabilityCall === "function") {
        const res = globalThis.__cavettoCapabilityCall("file.picker", "pick", {});
        capStatus.value = res?.status || "invoked";
      }
      attachmentName.value = "config-backup.json";
      syncInspector({ attachmentName: "config-backup.json" });
    };

    const handleProbeCamera = () => {
      if (typeof globalThis.__cavettoCapabilityCall === "function") {
        const res = globalThis.__cavettoCapabilityCall("media.camera", "probe", {});
        capStatus.value = res?.status || "unsupported";
      } else {
        capStatus.value = "unsupported";
      }
      syncInspector();
    };

    globalThis.__cavettoAppDrive = (cmd, arg) => {
      if (cmd === "tab") activeTab.value = arg;
      else if (cmd === "theme") theme.value = arg;
      else if (cmd === "endpoint") endpoint.value = String(arg);
      else if (cmd === "reset_fault") { saveState.value = "idle"; retryCount.value = 0; }
      syncInspector();
    };

    syncInspector();

    return () => {
      const t = themes[theme.value] || themes.dark;
      const sortedRows = sortAsc.value ? AUDIT_ROWS : [...AUDIT_ROWS].reverse();
      return h("column", { id: "settings-app", theme: theme.value, background: t.background, color: t.foreground, width: "full", height: "full", padding: 16, gap: 12 }, [
        h("row", { id: "header-bar", justify: "between", align: "center", gap: 8 }, [
          h("column", { gap: 2 }, [
            h(Typography, { id: "app-title", variant: "h2" }, () => "Cavetto Settings & Capability Console (Vue)"),
            h(Badge, { id: "status-badge", theme: theme.value, variant: saveState.value === "fault" ? "destructive" : "default" }, () => `status:${saveState.value} retries:${retryCount.value}`),
          ]),
          h(ButtonGroup, { id: "header-actions" }, () => [
            h(Button, { id: "theme-toggle-btn", theme: theme.value, variant: "outline", size: "sm", onClick: () => { theme.value = theme.value === "dark" ? "light" : "dark"; syncInspector(); } }, () => (theme.value === "dark" ? "Light Mode" : "Dark Mode")),
            h(Button, { id: "open-dialog-btn", theme: theme.value, variant: "secondary", size: "sm", onClick: () => { dialogOpen.value = true; } }, () => "Reset Profile"),
          ]),
        ]),
        h(Separator, { id: "header-sep" }),
        h(Tabs, { id: "main-tabs", value: activeTab.value, onValueChange: (v) => { activeTab.value = v; syncInspector(); }, items: [
          { value: "settings", label: "Settings & Retry" },
          { value: "data", label: "Data & Chart" },
          { value: "capabilities", label: "Capabilities" },
        ] }),
        activeTab.value === "settings"
          ? h("row", { gap: 12 }, [
              h("column", { flex: 1, gap: 10 }, [
                h(Card, { id: "settings-card", theme: theme.value, title: "Runtime Endpoint", description: "Validated via P0 contract + D4 retry" }, () => [
                  h(Field, { id: "endpoint-field", label: "API Endpoint URL" }, () => [h(Input, { id: "endpoint-input", value: endpoint.value, placeholder: "https://...", onInput: (v) => { endpoint.value = v; syncInspector(); } })]),
                  h("row", { gap: 12, align: "center" }, [
                    h(Checkbox, { id: "telemetry-check", label: "Emit Structured Evidence", checked: telemetry.value, onCheckedChange: (v) => { telemetry.value = v; syncInspector(); } }),
                    h(Switch, { id: "auto-retry-switch", label: "Auto Retry", checked: autoRetry.value, onCheckedChange: (v) => { autoRetry.value = v; syncInspector(); } }),
                  ]),
                  h("row", { gap: 8, align: "center" }, [
                    h(Select, { id: "env-select", value: selectedEnv.value, options: [{ value: "staging", label: "Staging" }, { value: "production", label: "Production" }], onValueChange: (v) => { selectedEnv.value = v; syncInspector(); } }),
                    h(Attachment, { id: "attach-file-btn", label: "Attach Config", fileName: attachmentName.value, onPick: handlePickAttachment }),
                  ]),
                  saveState.value === "fault" ? h(Alert, { id: "save-fault-alert", variant: "destructive", title: "Transient Save Failure" }, () => [h("label", { id: "fault-msg" }, "Temporary I/O timeout — click Retry Save to recover.")]) : null,
                  h("row", { gap: 8 }, [
                    h(Button, { id: "save-settings-btn", theme: theme.value, onClick: () => handleSave(false) }, () => "Save Settings"),
                    saveState.value === "fault" ? h(Button, { id: "retry-save-btn", theme: theme.value, variant: "destructive", onClick: () => handleSave(true) }, () => "Retry Save") : null,
                  ].filter(Boolean)),
                ]),
              ]),
              h("column", { width: 260, gap: 10 }, [h(Card, { id: "schedule-card", theme: theme.value, title: "Maintenance Window" }, () => [h(Calendar, { id: "schedule-calendar", selectedDay: selectedDay.value, onSelectDay: (d) => { selectedDay.value = d; syncInspector(); } })])]),
            ])
          : activeTab.value === "data"
          ? h("row", { gap: 12 }, [
              h("column", { flex: 1, gap: 8 }, [h(DataTable, { id: "audit-table", columns: [{ key: "seq", header: "#" }, { key: "event", header: "Event" }, { key: "status", header: "Outcome" }], rows: sortedRows, onSort: () => { sortAsc.value = !sortAsc.value; } }), h(Pagination, { id: "audit-pagination", page: page.value, totalPages: 6, onPageChange: (p) => { page.value = p; } })]),
              h("column", { width: 260, gap: 8 }, [h(Card, { id: "chart-card", theme: theme.value, title: "Frame & JSI Latency" }, () => [h(Chart, { id: "latency-chart", values: [22, 48, 35, 82, 54] })]), h(Trace, { id: "trace-panel", spans: [{ name: "ui.act", status: "complete" }, { name: "scene.commit", status: "complete" }] })]),
            ])
          : h(Card, { id: "cap-card", theme: theme.value, title: "Host Capability & Permission Probes" }, () => [
              h("label", { id: "cap-status-label" }, `Capability Probe Status: ${capStatus.value}`),
              h("row", { gap: 8 }, [
                h(Button, { id: "probe-camera-btn", theme: theme.value, variant: "outline", onClick: handleProbeCamera }, () => "Probe Linux Camera (Honest Unsupported)"),
                h(Button, { id: "pick-file-cap-btn", theme: theme.value, variant: "secondary", onClick: handlePickAttachment }, () => "Invoke File Picker Capability"),
              ]),
            ]),
        saveState.value === "saved" ? h(Toast, { id: "saved-toast", open: true, title: "Settings Saved", description: `Endpoint ${endpoint.value} committed.` }) : null,
        h(Dialog, { id: "confirm-dialog", open: dialogOpen.value, onOpenChange: (v) => { dialogOpen.value = v; }, title: "Confirm Profile Reset", description: "Reset transient retry counter and restore default staging state." }, () => [
          h("row", { gap: 8 }, [
            h(Button, { id: "dialog-confirm-btn", variant: "destructive", onClick: () => { saveState.value = "idle"; retryCount.value = 0; dialogOpen.value = false; syncInspector(); } }, () => "Confirm Reset"),
            h(Button, { id: "dialog-cancel-btn", variant: "outline", onClick: () => { dialogOpen.value = false; } }, () => "Cancel"),
          ]),
        ]),
      ].filter(Boolean));
    };
  },
};

const root = resetScene();
createApp(App).mount(root);
flush();
globalThis.__cavettoTick = async () => {
  await Promise.resolve();
  await Promise.resolve();
  return flush();
};
