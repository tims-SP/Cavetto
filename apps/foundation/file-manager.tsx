// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/product/features/FTR-ECO-003-article-save.md
import { start, Heading, Action, searchKey, theme } from "./app.tsx";
import { createMemo, createSignal, Show } from "solid-js";
import { Input } from "../../packages/ui-kit/solid/index.js";
import { FilterSummary } from "./work-list.tsx";

interface SaveReceipt {
  status?: string;
  bytes?: number;
  sha256?: string;
  file?: string;
}

interface FileTask {
  id: string;
  phase: string;
  totalBytes: number;
}

interface StorageSpace {
  total_bytes?: number;
  file_count?: number;
}

interface StorageInfo {
  system?: StorageSpace;
  app_sandboxes?: StorageSpace[];
  cavetto_home?: StorageSpace;
  host_directory_sync_supported?: boolean;
}

interface FileState {
  backend?: string;
  picker?: string;
  files: string[];
  listError?: string;
  task?: FileTask;
  receipt?: SaveReceipt;
  storage?: StorageInfo;
  storageError?: string;
  canImportFiles?: boolean;
  canOpenHome?: boolean;
  importPending?: boolean;
  importStatus?: string;
}

function quantity(value: number, unit: "app" | "file" | "byte") {
  return value + " " + unit + (value === 1 ? "" : "s");
}

function detail(result?: SaveReceipt) {
  switch (result?.status) {
    case "saved": return "Verified · " + quantity(result.bytes ?? 0, "byte");
    case "recovered": return `Content verified after interruption  ·  ${quantity(result.bytes ?? 0, "byte")}  ·  Original save unconfirmed`;
    case "conflict": return "This file already exists. Choose a different folder.";
    case "cancelled": return "Save cancelled";
    case "failed": return "Could not save the file.";
    case "unknown": return "Check the destination before retrying.";
    default: return "";
  }
}

const phases: Record<string, string> = {
  waiting: "Waiting for the library",
  preparing: "Preparing file",
  cancelling: "Cancelling…",
  committing: "Writing file",
  verifying: "Checking saved file",
};

function taskText({ task, receipt }: Pick<FileState, "task" | "receipt">) {
  if (!task) return "";
  if (task.phase === "finished") {
    if (receipt?.status === "cancelled") return "No file was created.";
    if (receipt?.status === "saved") return "Export complete";
    return "Save request";
  }
  return `${phases[task.phase] ?? task.phase}  ·  ${quantity(task.totalBytes, "byte")}`;
}

function storageSummary(storage?: StorageInfo) {
  if (!storage) return "";
  const sysBytes = storage.system?.total_bytes ?? 0;
  const appCount = storage.app_sandboxes?.length ?? 0;
  const sbxBytes = (storage.app_sandboxes || []).reduce((acc, s) => acc + (s.total_bytes || 0), 0);
  const homeBytes = storage.cavetto_home?.total_bytes ?? 0;
  const homeCount = storage.cavetto_home?.file_count ?? 0;
  return [
    "System · " + size(sysBytes),
    "App storage · " + size(sbxBytes) + " across " + quantity(appCount, "app"),
    "Cavetto Home · " + size(homeBytes) + " across " + quantity(homeCount, "file"),
  ].join("\n");
}

function size(bytes: number) {
  if (bytes >= 1048576) return (bytes / 1048576).toFixed(1) + " MiB";
  if (bytes >= 1024) return (bytes / 1024).toFixed(1) + " KiB";
  return bytes + " B";
}

start<FileState>({ files: [] }, (state, request) => {
  const [query, setQuery] = createSignal("");
  const [receiptDetails, setReceiptDetails] = createSignal<string>();
  const receipt = () => state().receipt;
  const saving = () => state().task && state().task?.phase !== "finished";
  type Scope = "All" | "Imports" | "Documents" | "Archive";
  const [scope, setScope] = createSignal<Scope>("All");
  const scopePrefix = createMemo(() => (scope() === "All" ? "" : `${scope()}/`));
  const active = createMemo(() => Boolean(query()) || scope() !== "All");
  const clear = () => {
    setScope("All");
    setQuery("");
  };
  const matches = createMemo(() => {
    const q = searchKey(query().trim());
    return state().files.filter((file) => file.startsWith(scopePrefix()) && (!q || searchKey(file).includes(q)));
  });
  const listing = () => state().listError || matches().join("\n") || (active() ? "" : "No saved files yet.");
  const expanded = () => !!receipt()?.sha256 && receiptDetails() === receipt()?.sha256;
  return (
    <column id="files" minWidth={0} gap={14} flexShrink={0} width="full">
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>Files</Heading>
        <Show when={state().backend}>
          <label id="file-storage" color={theme().muted} fontSize={13}>{"Browser library · " + state().backend}</label>
        </Show>
      </row>
      <Show when={state().picker}>
        <column gap={10} background={theme().group} padding={12} radius={10} minWidth={0}>
          <Heading id="picker-title" level={3}>{"Save “" + state().picker + "” in"}</Heading>
          <row flexWrap={true} gap={6}>
            <Action id="save-documents" primary onClick={() => request("documents")}>Documents</Action>
            <Action id="save-archive" onClick={() => request("archive")}>Archive</Action>
            <Action id="save-cancel" quiet onClick={() => request("cancel")}>Cancel</Action>
          </row>
        </column>
      </Show>
      <Show when={state().task}>
        <row gap={10} align="center" flexWrap={true}>
          <label id="file-task" color={theme().muted} value={JSON.stringify(state().task)}>{taskText(state())}</label>
          <Show when={state().task?.phase === "waiting" || state().task?.phase === "preparing"}>
            <Action id="save-stop" onClick={() => request("stop", { id: state().task?.id })}>Cancel save</Action>
          </Show>
        </row>
      </Show>
      <Show when={receipt()}>
        <column gap={8} minWidth={0}>
          <row align="center" flexWrap={true} gap={10}>
            <label id="file-receipt" role="status" value={JSON.stringify(receipt())}
              color={receipt()?.status === "saved" ? theme().good : theme().ink}>{detail(receipt())}</label>
            <Show when={receipt()?.sha256}>
              <Action id="file-receipt-toggle" compact quiet
                onClick={() => setReceiptDetails(expanded() ? undefined : receipt()?.sha256)}>
                {expanded() ? "Hide receipt" : "Show receipt"}
              </Action>
            </Show>
          </row>
          <Show when={expanded()}>
            <column gap={8} radius={9} padding={10} background={theme().group}>
              <label color={theme().ink}>{receipt()?.file}</label>
              <label color={theme().muted} fontSize={13}>SHA-256</label>
              <label id="file-digest" fontSize={13} color={theme().ink}>
                {receipt()?.sha256?.match(/.{1,16}/g)?.join(" ")}
              </label>
            </column>
          </Show>
        </column>
      </Show>
      <row minWidth={0} gap={14} flexWrap={true} align="start">
        <column width={306} minWidth={0} flexGrow={2} flexShrink={1} gap={10}>
          <Heading level={2}>Cavetto Home</Heading>
          <Show when={!state().picker && !saving()
            && (state().canImportFiles || state().canOpenHome || state().importStatus)}>
            <column id="files-library" gap={8} minWidth={0}>
              <Show when={!state().importPending} fallback={
                <Action id="files-cancel-import" onClick={() => request("cancel_import")}>Cancel selection</Action>
              }>
                <row gap={8} flexWrap={true}>
                  <Show when={state().canImportFiles}>
                    <Action id="files-import" primary onClick={() => request("import_files")}>Import a file…</Action>
                  </Show>
                  <Show when={state().canOpenHome}>
                    <Action id="files-open-home" onClick={() => request("open_home_folder")}>Open folder</Action>
                  </Show>
                </row>
              </Show>
              <Show when={state().importStatus}>
                <label id="files-import-status" role="status" color={theme().ink}>{state().importStatus}</label>
              </Show>
              <Show when={state().canImportFiles}>
                <label color={theme().muted} fontSize={13}>Import one image, book or video up to 32 MiB. Originals stay in place.</label>
              </Show>
            </column>
          </Show>
          <Show when={!state().listError && (state().files.length > 1 || active())}>
            <row flexWrap={true} gap={6}>
              <Action compact id="file-scope-all" primary={scope() === "All"} onClick={() => setScope("All")}>All</Action>
              <Action compact id="file-scope-imports" primary={scope() === "Imports"} onClick={() => setScope("Imports")}>Imports</Action>
              <Action compact id="file-scope-documents" primary={scope() === "Documents"} onClick={() => setScope("Documents")}>Documents</Action>
              <Action compact id="file-scope-archive" primary={scope() === "Archive"} onClick={() => setScope("Archive")}>Archive</Action>
            </row>
            <Input id="file-search" name="Find files" theme={theme().name} placeholder="Filter by name"
              value={query()} onInput={value => setQuery(value)} />
            <Show when={active()}>
              <FilterSummary id="file" count={matches().length} onClear={clear} />
            </Show>
          </Show>
          <label id="file-list" width="full" color={state().listError ? theme().bad : theme().ink}>{listing()}</label>
        </column>
        <Show when={state().storage}>
          <column id="storage-spaces-panel" width={232} minWidth={0} flexGrow={1} flexShrink={1}
            padding={12} radius={12} gap={10} background={theme().group}>
            <Heading level={3}>Storage</Heading>
            <label id="storage-spaces-summary" value={JSON.stringify(state().storage)} color={theme().ink} fontSize={13}>
              {storageSummary(state().storage)}
            </label>
            <label id="storage-sync-status" color={theme().muted} fontSize={13}>
              {state().storage?.host_directory_sync_supported ? "Host sync: On" : "Host sync: Unsupported"}
            </label>
            <Action id="storage-cleanup-caches" disabled={!!saving()} quiet
              onClick={() => request("cleanup_caches")}>Clean caches</Action>
          </column>
        </Show>
        <Show when={state().storageError}>
          <label id="storage-error" color={theme().bad}>{state().storageError}</label>
        </Show>
      </row>
    </column>
  );
});
