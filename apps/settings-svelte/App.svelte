<svelte:options customRenderer="../../renderers/svelte.js" />
<script>
  import { themes } from "../../packages/ui-kit/tokens.js";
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
  } from "../../packages/ui-kit/svelte/index.js";

  const AUDIT_ROWS = Array.from({ length: 60 }, (_, i) => ({
    id: `row-${i + 1}`,
    seq: String(i + 1),
    event: i % 3 === 0 ? "settings.saved" : i % 3 === 1 ? "capability.eval" : "network.egress",
    status: i % 5 === 0 ? "retried" : "ok",
  }));

  let theme = $state("dark");
  let activeTab = $state("settings");
  let endpoint = $state("https://api.example.com/v1/settings");
  let telemetry = $state(true);
  let autoRetry = $state(true);
  let saveState = $state("idle");
  let retryCount = $state(0);
  let dialogOpen = $state(false);
  let selectedEnv = $state("staging");
  let selectedDay = $state(4);
  let attachmentName = $state("");
  let capStatus = $state("unprobed");
  let page = $state(1);
  let sortAsc = $state(true);

  let t = $derived(themes[theme] || themes.dark);
  let sortedRows = $derived(sortAsc ? AUDIT_ROWS : [...AUDIT_ROWS].reverse());

  function syncInspector(extra = {}) {
    globalThis.__cavettoInspectorPublish?.("settings", {
      theme, activeTab, endpoint, telemetry, autoRetry, saveState,
      retryCount, selectedEnv, selectedDay, capStatus,
      apiKey: "demo-secret-key-do-not-leak",
      ...extra,
    });
  }

  function handleSave(isRetry = false) {
    const injectFirstFault = globalThis.__cavettoFaultMode !== "disabled" && retryCount === 0 && !isRetry;
    if (injectFirstFault) {
      saveState = "fault";
      retryCount += 1;
      syncInspector();
      return;
    }
    saveState = "saved";
    if (isRetry) retryCount += 1;
    syncInspector();
  }

  function handlePickAttachment() {
    if (typeof globalThis.__cavettoCapabilityCall === "function") {
      const res = globalThis.__cavettoCapabilityCall("file.picker", "pick", {});
      capStatus = res?.status || "invoked";
    }
    attachmentName = "config-backup.json";
    syncInspector();
  }

  function handleProbeCamera() {
    if (typeof globalThis.__cavettoCapabilityCall === "function") {
      const res = globalThis.__cavettoCapabilityCall("media.camera", "probe", {});
      capStatus = res?.status || "unsupported";
    } else {
      capStatus = "unsupported";
    }
    syncInspector();
  }

  globalThis.__cavettoAppDrive = (cmd, arg) => {
    if (cmd === "tab") activeTab = arg;
    else if (cmd === "theme") theme = arg;
    else if (cmd === "endpoint") endpoint = String(arg);
    else if (cmd === "reset_fault") { saveState = "idle"; retryCount = 0; }
    syncInspector();
  };

  syncInspector();
</script>

<column id="settings-app" {theme} background={t.background} color={t.foreground} width="full" height="full" padding={16} gap={12}>
  <row id="header-bar" justify="between" align="center" gap={8}>
    <column gap={2}>
      <Typography id="app-title" variant="h2" text="Cavetto Settings & Capability Console (Svelte)" />
      <Badge id="status-badge" {theme} variant={saveState === "fault" ? "destructive" : "default"} label={`status:${saveState} retries:${retryCount}`} />
    </column>
    <ButtonGroup id="header-actions">
      <Button id="theme-toggle-btn" {theme} variant="outline" size="sm" label={theme === "dark" ? "Light Mode" : "Dark Mode"} onclick={() => { theme = theme === "dark" ? "light" : "dark"; syncInspector(); }} />
      <Button id="open-dialog-btn" {theme} variant="secondary" size="sm" label="Reset Profile" onclick={() => dialogOpen = true} />
    </ButtonGroup>
  </row>

  <Separator id="header-sep" />

  <Tabs id="main-tabs" value={activeTab} onValueChange={(v) => { activeTab = v; syncInspector(); }} items={[
    { value: "settings", label: "Settings & Retry" },
    { value: "data", label: "Data & Chart" },
    { value: "capabilities", label: "Capabilities" },
  ]} />

  {#if activeTab === "settings"}
    <row gap={12}>
      <column flex={1} gap={10}>
        <Card id="settings-card" {theme} title="Runtime Endpoint" description="Validated via P0 contract + D4 retry">
          <Field id="endpoint-field" label="API Endpoint URL">
            <Input id="endpoint-input" value={endpoint} placeholder="https://..." oninput={(v) => { endpoint = v; syncInspector(); }} />
          </Field>
          <row gap={12} align="center">
            <Checkbox id="telemetry-check" label="Emit Structured Evidence" checked={telemetry} onCheckedChange={(v) => { telemetry = v; syncInspector(); }} />
            <Switch id="auto-retry-switch" label="Auto Retry" checked={autoRetry} onCheckedChange={(v) => { autoRetry = v; syncInspector(); }} />
          </row>
          <row gap={8} align="center">
            <Select id="env-select" value={selectedEnv} options={[{ value: "staging", label: "Staging" }, { value: "production", label: "Production" }]} onValueChange={(v) => { selectedEnv = v; syncInspector(); }} />
            <Attachment id="attach-file-btn" label="Attach Config" fileName={attachmentName} onPick={handlePickAttachment} />
          </row>
          {#if saveState === "fault"}
            <Alert id="save-fault-alert" variant="destructive" title="Transient Save Failure">
              <label id="fault-msg">Temporary I/O timeout — click Retry Save to recover.</label>
            </Alert>
          {/if}
          <row gap={8}>
            <Button id="save-settings-btn" {theme} label="Save Settings" onclick={() => handleSave(false)} />
            {#if saveState === "fault"}
              <Button id="retry-save-btn" {theme} variant="destructive" label="Retry Save" onclick={() => handleSave(true)} />
            {/if}
          </row>
        </Card>
      </column>
      <column width={260} gap={10}>
        <Card id="schedule-card" {theme} title="Maintenance Window">
          <Calendar id="schedule-calendar" {selectedDay} onSelectDay={(d) => { selectedDay = d; syncInspector(); }} />
        </Card>
      </column>
    </row>
  {:else if activeTab === "data"}
    <row gap={12}>
      <column flex={1} gap={8}>
        <DataTable id="audit-table" columns={[{ key: "seq", header: "#" }, { key: "event", header: "Event" }, { key: "status", header: "Outcome" }]} rows={sortedRows} onSort={() => sortAsc = !sortAsc} />
        <Pagination id="audit-pagination" {page} totalPages={6} onPageChange={(p) => page = p} />
      </column>
      <column width={260} gap={8}>
        <Card id="chart-card" {theme} title="Frame & JSI Latency"><Chart id="latency-chart" values={[22, 48, 35, 82, 54]} /></Card>
        <Trace id="trace-panel" spans={[{ name: "ui.act", status: "complete" }, { name: "scene.commit", status: "complete" }]} />
      </column>
    </row>
  {:else}
    <Card id="cap-card" {theme} title="Host Capability & Permission Probes">
      <label id="cap-status-label">{`Capability Probe Status: ${capStatus}`}</label>
      <row gap={8}>
        <Button id="probe-camera-btn" {theme} variant="outline" label="Probe Linux Camera (Honest Unsupported)" onclick={handleProbeCamera} />
        <Button id="pick-file-cap-btn" {theme} variant="secondary" label="Invoke File Picker Capability" onclick={handlePickAttachment} />
      </row>
    </Card>
  {/if}

  {#if saveState === "saved"}
    <Toast id="saved-toast" open={true} title="Settings Saved" description={`Endpoint ${endpoint} committed.`} />
  {/if}

  <Dialog id="confirm-dialog" open={dialogOpen} onOpenChange={(v) => dialogOpen = v} title="Confirm Profile Reset" description="Reset transient retry counter and restore default staging state.">
    <row gap={8}>
      <Button id="dialog-confirm-btn" variant="destructive" label="Confirm Reset" onclick={() => { saveState = "idle"; retryCount = 0; dialogOpen = false; syncInspector(); }} />
      <Button id="dialog-cancel-btn" variant="outline" label="Cancel" onclick={() => dialogOpen = false} />
    </row>
  </Dialog>
</column>
