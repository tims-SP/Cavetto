import { start, Heading, Action } from "./app.tsx";
import { Show } from "solid-js";

interface SaveReceipt {
  status?: string;
  bytes?: number;
  sha256?: string;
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

function detail(result?: SaveReceipt) {
  switch (result?.status) {
    case "saved": return `Verified  ·  ${result.bytes ?? 0} bytes  ·  SHA-256  ${(result.sha256 || "").slice(0,12)}…`;
    case "recovered": return `Content verified after interruption  ·  ${result.bytes ?? 0} bytes  ·  Original save unconfirmed`;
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
  return `${phases[task.phase] ?? task.phase}  ·  ${task.totalBytes} bytes`;
}

function storageSummary(storage?: StorageInfo) {
  if (!storage) return "";
  const sysBytes = storage.system?.total_bytes ?? 0;
  const appCount = storage.app_sandboxes?.length ?? 0;
  const sbxBytes = (storage.app_sandboxes || []).reduce((acc, s) => acc + (s.total_bytes || 0), 0);
  const homeBytes = storage.cavetto_home?.total_bytes ?? 0;
  const homeCount = storage.cavetto_home?.file_count ?? 0;
  return `Sys ${sysBytes}B · App(${appCount}) ${sbxBytes}B · Home(${homeCount}) ${homeBytes}B`;
}

start<FileState>({ files: [] }, (state, request) => (
  <column id="files" gap={8}>
    <Heading>File manager</Heading>
    <Show when={state().backend}>
      <label id="file-storage" color="#46655F">{`Browser library · ${state().backend}`}</label>
    </Show>
    <Show when={state().picker}>
      <label id="picker-title" color="#234239">{`Save “${state().picker}” in`}</label>
      <row flexWrap={true} gap={8}>
        <Action id="save-documents" primary onClick={() => request("documents")}>Documents</Action>
        <Action id="save-archive" onClick={() => request("archive")}>Archive</Action>
        <Action id="save-cancel" onClick={() => request("cancel")}>Cancel</Action>
      </row>
    </Show>
    <Show when={state().task}>
      <label id="file-task" color="#46655F" value={JSON.stringify(state().task)}>
        {taskText(state())}
      </label>
      <Show when={state().task?.phase === "waiting" || state().task?.phase === "preparing"}>
        <Action id="save-stop" onClick={() => request("stop", { id: state().task?.id })}>Cancel save</Action>
      </Show>
    </Show>
    <Show when={!state().picker && (!state().task || state().task?.phase === "finished")
      && (state().canImportFiles || state().canOpenHome || state().importStatus)}>
      <column id="files-library" gap={6}>
        <label color="#234239">Cavetto Home</label>
        <Show when={state().canImportFiles}>
          <label color="#46655F">Choose an image, book or video up to 32 MiB. Imports keep the original file.</label>
        </Show>
        <Show when={!state().importPending} fallback={
          <Action id="files-cancel-import" onClick={() => request("cancel_import")}>Cancel selection</Action>
        }>
          <row flexWrap={true} gap={8}>
            <Show when={state().canImportFiles}>
              <Action id="files-import" primary onClick={() => request("import_files")}>Import a file…</Action>
            </Show>
            <Show when={state().canOpenHome}>
              <Action id="files-open-home" onClick={() => request("open_home_folder")}>Open folder</Action>
            </Show>
          </row>
        </Show>
        <Show when={state().importStatus}>
          <label id="files-import-status" color="#234239">{state().importStatus}</label>
        </Show>
      </column>
    </Show>
    <label id="file-list" color={state().listError ? "#923B22" : "#354C47"}>
      {state().listError || state().files.join("\n") || "No saved files yet."}
    </label>
    <label id="file-receipt" value={JSON.stringify(state().receipt)} color="#145E52">{detail(state().receipt)}</label>
    <Show when={state().storageError}>
      <label id="storage-error" color="#923B22">{state().storageError}</label>
    </Show>
    <Show when={state().storage}>
      <column id="storage-spaces-panel" gap={4}>
        <label id="storage-spaces-summary" value={JSON.stringify(state().storage)} color="#46655F">
          {storageSummary(state().storage)}
        </label>
        <label id="storage-sync-status" color="#5C6F6B">
          {state().storage?.host_directory_sync_supported ? "Host sync: On" : "Host sync: Unsupported"}
        </label>
        <Action id="storage-cleanup-caches" onClick={() => request("cleanup_caches")}>Clean caches</Action>
      </column>
    </Show>
  </column>
));
