import { start, Heading, Action } from "./app.jsx";
import { Show } from "solid-js";

function detail(result) {
  switch (result?.status) {
    case "saved": return `Verified  ·  ${result.bytes} bytes  ·  SHA-256  ${result.sha256.slice(0,12)}…`;
    case "recovered": return `Content verified after interruption  ·  ${result.bytes} bytes  ·  Original save unconfirmed`;
    case "conflict": return "This file already exists. Choose a different folder.";
    case "cancelled": return "Save cancelled";
    case "failed": return "Could not save the file.";
    case "unknown": return "Check the destination before retrying.";
    default: return "";
  }
}

const phases = {
  waiting: "Waiting for the library",
  preparing: "Preparing file",
  cancelling: "Cancelling…",
  committing: "Writing file",
  verifying: "Checking saved file",
};

function taskText({task, receipt}) {
  if (!task) return "";
  if (task.phase === "finished") {
    if (receipt?.status === "cancelled") return "No file was created.";
    if (receipt?.status === "saved") return "Export complete";
    return "Save request";
  }
  return `${phases[task.phase]}  ·  ${task.totalBytes} bytes`;
}

function storageSummary(storage) {
  if (!storage) return "";
  const sysBytes = storage.system?.total_bytes ?? 0;
  const appCount = storage.app_sandboxes?.length ?? 0;
  const sbxBytes = (storage.app_sandboxes || []).reduce((acc, s) => acc + (s.total_bytes || 0), 0);
  const homeBytes = storage.cavetto_home?.total_bytes ?? 0;
  const homeCount = storage.cavetto_home?.file_count ?? 0;
  return `Spaces  ·  System ${sysBytes} B  ·  Sandboxes (${appCount}) ${sbxBytes} B  ·  Home (${homeCount}) ${homeBytes} B`;
}

start({files: []}, (state, request) => (
  <column id="files" gap={14}>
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
      <Show when={["waiting", "preparing"].includes(state().task?.phase)}>
        <Action id="save-stop" onClick={() => request("stop", {id:state().task.id})}>Cancel save</Action>
      </Show>
    </Show>
    <label id="file-list" color="#354C47">{state().files.join("\n") || "No saved files yet."}</label>
    <label id="file-receipt" value={JSON.stringify(state().receipt)} color="#145E52">{detail(state().receipt)}</label>
    <Show when={state().storage}>
      <column id="storage-spaces-panel" gap={8}>
        <label id="storage-spaces-summary" value={JSON.stringify(state().storage)} color="#46655F">
          {storageSummary(state().storage)}
        </label>
        <label id="storage-sync-status" color="#5C6F6B">
          {state().storage?.host_directory_sync_supported ? "Host sync: Active" : "Host sync: Unsupported (deferred across 6 platforms)"}
        </label>
        <row flexWrap={true} gap={8}>
          <Action id="storage-cleanup-caches" onClick={() => request("cleanup_caches")}>Clean caches</Action>
        </row>
      </column>
    </Show>
  </column>
));
