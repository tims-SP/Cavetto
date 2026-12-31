// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/product/features/FTR-ECO-003-article-save.md
import { start, Heading, Action, searchKey, theme } from "./app.tsx";
import { registerMessages, t } from "./i18n.ts";
import { createMemo, createSignal, Show } from "solid-js";
import { Input } from "../../packages/ui-kit/solid/index.js";
import { FilterSummary } from "./work-list.tsx";

interface SaveReceipt {
  status?: string;
  reason?: string;
  bytes?: number;
  sha256?: string;
  file?: string;
}

interface FileTask {
  id: string;
  phase: string;
  totalBytes: number;
  preparedBytes?: number;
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
  if (unit === "byte") return t(value === 1 ? "{count} byte" : "{count} bytes", { count: value });
  if (unit === "app") return t(value === 1 ? "{count} app" : "{count} apps", { count: value });
  return t(value === 1 ? "{count} file" : "{count} files", { count: value });
}

function detail(result?: SaveReceipt) {
  switch (result?.status) {
    case "saved": return t("Verified · {size}", { size: quantity(result.bytes ?? 0, "byte") });
    case "recovered": return t("Content verified after interruption  ·  {size}  ·  Original save unconfirmed", { size: quantity(result.bytes ?? 0, "byte") });
    case "conflict": return t("This file already exists. Choose a different folder.");
    case "cancelled": return t("Save cancelled");
    case "failed": return t("Could not save the file.");
    case "unknown": return t("Save unconfirmed. Check the destination before retrying.");
    default: return "";
  }
}

// The reason can come from the host or a saved record. Never display raw
// diagnostics. A new attempt starts on Board, with no retained write grant.
function recovery(result?: SaveReceipt) {
  if (result?.status === "cancelled") {
    return t("To try again, select the article on {board} and choose Save as…", { board: t("Board") });
  }
  if (result?.status !== "failed") return;
  switch (result.reason) {
    case "Destination unavailable":
      return t("The folder is unavailable. On {board}, choose Save as… and pick a different folder.", { board: t("Board") });
    case "Save access expired or denied":
    case "Board storage access expired":
      return t("Check access in Apps before starting a new save from {board}.", { board: t("Board") });
    case "I/O failure":
    case "Library unavailable":
    case "Files storage unavailable":
      return t("Check storage space and file access. On {board}, choose Save as… to try again.", { board: t("Board") });
    default:
      return t("Check your files first. To try again, select the article on {board} and choose Save as…", { board: t("Board") });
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
    if (receipt?.status === "cancelled") return t("No file was created.");
    if (receipt?.status === "saved") return t("Export complete");
    if (receipt?.status === "failed") return t("Export failed");
    return t("Save request");
  }
  const total = quantity(task.totalBytes, "byte");
  // Preparation can finish before publication. Only the receipt verifies a save.
  const prepared = task.preparedBytes;
  const progress = prepared !== undefined && Number.isSafeInteger(prepared) && prepared >= 0
    && prepared <= task.totalBytes ? t("{prepared} / {total} prepared", { prepared, total }) : total;
  const phase = phases[task.phase];
  return t("{phase}  ·  {progress}", { phase: phase ? t(phase) : task.phase, progress });
}

function storageSummary(storage?: StorageInfo) {
  if (!storage) return "";
  const sysBytes = storage.system?.total_bytes ?? 0;
  const appCount = storage.app_sandboxes?.length ?? 0;
  const sbxBytes = (storage.app_sandboxes || []).reduce((acc, s) => acc + (s.total_bytes || 0), 0);
  const homeBytes = storage.cavetto_home?.total_bytes ?? 0;
  const homeCount = storage.cavetto_home?.file_count ?? 0;
  return [
    t("System · {size}", { size: size(sysBytes) }),
    t("App storage · {size} across {count}", { size: size(sbxBytes), count: quantity(appCount, "app") }),
    t("Cavetto Home · {size} across {count}", { size: size(homeBytes), count: quantity(homeCount, "file") }),
  ].join("\n");
}

function size(bytes: number) {
  if (bytes >= 1048576) return (bytes / 1048576).toFixed(1) + " MiB";
  if (bytes >= 1024) return (bytes / 1024).toFixed(1) + " KiB";
  return bytes + " B";
}

start<FileState>({ files: [] }, (state, request) => {
  // Only a receipt identifies one exact path. Editing the field returns to
  // ordinary, normalized substring search, even if the text is unchanged.
  const [filter, setFilter] = createSignal<string | { exact: string }>("");
  const query = () => {
    const value = filter();
    return typeof value === "string" ? value : value.exact;
  };
  const [receiptDetails, setReceiptDetails] = createSignal<string>();
  const receipt = () => state().receipt;
  const saving = () => state().task && state().task?.phase !== "finished";
  // The title can repeat across Save As requests. Without a picker ID, keep
  // presses scoped to the host snapshot that presented these destinations.
  const picker = createMemo(() => {
    const frame = state();
    if (!frame.picker) return;
    return { title: frame.picker, frame };
  });
  type Scope = "All" | "Imports" | "Documents" | "Archive";
  const [scope, setScope] = createSignal<Scope>("All");
  const scopePrefix = createMemo(() => (scope() === "All" ? "" : `${scope()}/`));
  const active = createMemo(() => Boolean(query()) || scope() !== "All");
  const clear = () => {
    setScope("All");
    setFilter("");
  };
  const matches = createMemo(() => {
    const value = filter();
    if (typeof value !== "string") {
      return state().files.filter(file => file === value.exact && file.startsWith(scopePrefix()));
    }
    const q = searchKey(value.trim());
    return state().files.filter((file) => file.startsWith(scopePrefix()) && (!q || searchKey(file).includes(q)));
  });
  const listing = () => state().listError || matches().join("\n") || (active() ? "" : t("No saved files yet."));
  // A digest may be shared by multiple saves to different destinations.
  const receiptKey = () => JSON.stringify([state().task?.id, receipt()?.status, receipt()?.file, receipt()?.sha256]);
  const receiptPath = createMemo(() => {
    const result = receipt();
    if (!result?.file || !["saved", "recovered", "conflict"].includes(result.status ?? "")) return;
    return result.file;
  });
  const verifiedDigest = () => receipt()?.status === "saved" || receipt()?.status === "recovered"
    ? receipt()?.sha256 : undefined;
  const hasDetails = () => !!verifiedDigest() || !!receiptPath();
  const expanded = () => hasDetails() && receiptDetails() === receiptKey();
  const listed = () => !!receiptPath() && state().files.includes(receiptPath() ?? "");
  function locate() {
    const path = receiptPath();
    if (!path || !listed() || state().listError) return;
    setScope("All");
    setFilter({ exact: path });
  }
  return (
    <column id="files" minWidth={0} gap={14} flexShrink={0} width="full">
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>Files</Heading>
        <Show when={state().backend}>
          <label id="file-storage" color={theme().muted} fontSize={13}>{t("Browser library · {source}", { source: state().backend ?? "" })}</label>
        </Show>
      </row>
      <Show when={picker()} keyed>
        {current => (
          <column gap={10} background={theme().group} padding={12} radius={10} minWidth={0}>
            <Heading id="picker-title" level={3}>{t("Save “{title}” in Cavetto Home", { title: current.title })}</Heading>
            {/* The host offers only a title. Import and sync support confer no remote save grant. */}
            <label id="save-destination-scope" role="status" width="full" color={theme().muted} fontSize={13}>
              {t("WebDAV is unavailable for this save.")}
            </label>
            <row flexWrap={true} gap={6}>
              <Action id="save-documents" primary onClick={() => { if (state() === current.frame) request("documents"); }}>Documents</Action>
              <Action id="save-archive" onClick={() => { if (state() === current.frame) request("archive"); }}>Archive</Action>
              <Action id="save-cancel" quiet onClick={() => { if (state() === current.frame) request("cancel"); }}>Cancel</Action>
            </row>
          </column>
        )}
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
              width={receipt()?.status === "saved" ? undefined : "full"} minWidth={0}
              color={receipt()?.status === "saved" ? theme().good : theme().ink}>{detail(receipt())}</label>
            <Show when={hasDetails()}>
              <Action id="file-receipt-toggle" compact quiet
                onClick={() => setReceiptDetails(expanded() ? undefined : receiptKey())}>
                {expanded() ? t("Hide receipt") : t("Show receipt")}
              </Action>
            </Show>
          </row>
          <Show when={!saving() && !state().picker && recovery(receipt())}>
            <label id="file-recovery" width="full" fontSize={13} color={theme().muted}>{recovery(receipt())}</label>
          </Show>
          <Show when={expanded()}>
            <column gap={8} radius={9} padding={10} background={theme().group}>
              <label id="file-receipt-path" color={theme().ink}>{receipt()?.file}</label>
              <Show when={receiptPath() && !state().listError}>
                <Show when={listed()} fallback={
                  <label role="status" color={theme().warn} fontSize={13}>{t("This path is no longer listed in Home.")}</label>
                }>
                  <row gap={8} flexWrap={true}>
                    <Action id="file-receipt-locate" compact onClick={locate}>Find in Home</Action>
                  </row>
                  <label color={theme().muted} fontSize={13}>
                    {receipt()?.status === "conflict"
                      ? t("The existing file was not verified. Check its contents before using it.")
                      : t("Open {books} and choose Saved articles & excerpts to import this copy, or find it on your shelf.", { books: t("Books") })}
                  </label>
                </Show>
              </Show>
              <Show when={verifiedDigest()}>
                <label color={theme().muted} fontSize={13}>SHA-256</label>
                <label id="file-digest" fontSize={13} color={theme().ink}>
                  {verifiedDigest()?.match(/.{1,16}/g)?.join(" ")}
                </label>
              </Show>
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
                <label color={theme().muted} fontSize={13}>{t("Import one image, book or video up to 32 MiB. Originals stay in place.")}</label>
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
            <Input id="file-search" name={t("Find files")} theme={theme().name} placeholder={t("Filter by name")}
              value={query()} onInput={value => setFilter(value)} />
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
              {state().storage?.host_directory_sync_supported ? t("Host sync: On") : t("Host sync: Unsupported")}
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

registerMessages("zh-CN", {
  "Board": "看板",
  "Books": "图书",
  "Files": "文件",
  "{count} byte": "{count} 字节",
  "{count} bytes": "{count} 字节",
  "{count} app": "{count} 个应用",
  "{count} apps": "{count} 个应用",
  "{count} file": "{count} 个文件",
  "{count} files": "{count} 个文件",
  "Verified · {size}": "已验证 · {size}",
  "Content verified after interruption  ·  {size}  ·  Original save unconfirmed": "中断后内容已验证  ·  {size}  ·  原保存未确认",
  "This file already exists. Choose a different folder.": "此文件已存在。请选择其他文件夹。",
  "Save cancelled": "已取消保存",
  "Could not save the file.": "无法保存该文件。",
  "Save unconfirmed. Check the destination before retrying.": "保存未确认。请先检查目标位置再重试。",
  "To try again, select the article on {board} and choose Save as…": "要重试，请在{board}上选择文章并选择“另存为…”",
  "The folder is unavailable. On {board}, choose Save as… and pick a different folder.": "文件夹不可用。请在{board}上选择“另存为…”，并选择其他文件夹。",
  "Check access in Apps before starting a new save from {board}.": "从{board}发起新的保存前，请先在“应用”中检查访问权限。",
  "Check storage space and file access. On {board}, choose Save as… to try again.": "请检查存储空间和文件访问权限。在{board}上选择“另存为…”以重试。",
  "Check your files first. To try again, select the article on {board} and choose Save as…": "请先检查你的文件。要重试，请在{board}上选择文章并选择“另存为…”",
  "Waiting for the library": "正在等待资料库",
  "Preparing file": "正在准备文件",
  "Cancelling…": "正在取消…",
  "Writing file": "正在写入文件",
  "Checking saved file": "正在检查已保存的文件",
  "No file was created.": "未创建文件。",
  "Export complete": "导出完成",
  "Export failed": "导出失败",
  "Save request": "保存请求",
  "{prepared} / {total} prepared": "{prepared} / {total} 已准备",
  "{phase}  ·  {progress}": "{phase}  ·  {progress}",
  "System · {size}": "系统 · {size}",
  "App storage · {size} across {count}": "应用存储 · {size}，共 {count}",
  "Cavetto Home · {size} across {count}": "Cavetto 主目录 · {size}，共 {count}",
  "Browser library · {source}": "浏览器资料库 · {source}",
  "Save “{title}” in Cavetto Home": "在 Cavetto 主目录中保存“{title}”",
  "WebDAV is unavailable for this save.": "此保存不可使用 WebDAV。",
  "Documents": "文档",
  "Archive": "归档",
  "Cancel": "取消",
  "Cancel save": "取消保存",
  "Hide receipt": "隐藏回执",
  "Show receipt": "显示回执",
  "This path is no longer listed in Home.": "主目录中不再列出此路径。",
  "Find in Home": "在主目录中查找",
  "The existing file was not verified. Check its contents before using it.": "未验证现有文件。使用前请检查其内容。",
  "Open {books} and choose Saved articles & excerpts to import this copy, or find it on your shelf.": "打开{books}并选择“已保存的文章与摘录”以导入此副本，或在书架上找到它。",
  "Cavetto Home": "Cavetto 主目录",
  "Cancel selection": "取消选择",
  "Import a file…": "导入文件…",
  "Open folder": "打开文件夹",
  "Import one image, book or video up to 32 MiB. Originals stay in place.": "导入一张图片、一本图书或一个视频，大小不超过 32 MiB。原始文件保留在原处。",
  "All": "全部",
  "Imports": "导入",
  "Find files": "查找文件",
  "Filter by name": "按名称筛选",
  "No saved files yet.": "尚无已保存的文件。",
  "Storage": "存储",
  "Host sync: On": "宿主同步：开启",
  "Host sync: Unsupported": "宿主同步：不支持",
  "Clean caches": "清理缓存",
});
