// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/product/features/FTR-ECO-003-article-save.md
import { start, Heading, Action, searchKey, theme } from "./app.tsx";
import { createEffect, createMemo, createSignal, flush, For, onCleanup, Show } from "solid-js";
import { Input } from "../../packages/ui-kit/solid/index.js";
import { FilterSummary } from "./work-list.tsx";
import { FileReceiptDetails } from "./file-receipt-details.tsx";
import { filesBoardMessage, type FilesBoardReceipt } from "./files-board-share.ts";
import { filesWebDAVPlan, MAX_ARTICLE_BYTES } from "./files-webdav.ts";

interface SaveReceipt {
  status?: string;
  reason?: string;
  bytes?: number;
  sha256?: string;
  file?: string;
}

interface FileTask {
  id: string | number;
  phase: string;
  totalBytes: number;
  preparedBytes?: number;
}

interface StorageSpace {
  cache_bytes?: number;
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
  webdavAccess?: "allow" | "revoke";
  remoteOffer?: { id: string; label: string; reviewRequired?: boolean };
  remoteReview?: {
    id: string; label: string; step: "update" | "allow" | "upload";
    title?: string; name?: string; bytes?: number;
  };
  remoteNotice?: string;
  remoteReceipt?: boolean;
  remoteCheck?: { id: string; label: string };
  remoteCheckpoint?: { id: string; label: string };
  files: string[];
  listError?: string;
  fileHomeReview?: { id: string; step: "read" | "share"; file: string };
  filePreviewEpoch?: string;
  fileMarkdownPreview?: boolean;
  filePngPreview?: boolean;
  filePreviewCancelId?: string;
  filePreview?: { file: string; text: string; image?: string; closeId?: string };
  fileDownload?: string;
  filePreviewStatus?: string;
  fileSharing?: {
    generation: number; blocked: boolean; selection?: string; shared?: string;
    receipt?: FilesBoardReceipt; status?: string;
  };
  task?: FileTask;
  receipt?: SaveReceipt;
  storage?: StorageInfo;
  storageError?: string;
  canImportFiles?: boolean;
  canOpenHome?: boolean;
  importPending?: boolean;
  importCancelId?: string;
  importStatus?: string;
}

// Web binds the button to the individual selection. A native pending
// request has no public handle, so retain only its original frame.
function importChoice(frame: FileState) {
  return frame.importCancelId || (frame.importPending ? frame : undefined);
}

function isImagePng(file: string) {
  return /^Documents\/images\/image-[a-f0-9]{16}\.png$/.test(file);
}

function isBookMarkdown(file: string) {
  return /^Documents\/books\/excerpt-[a-f0-9]{12}\.md$/.test(file);
}

function isHomeTextExport(file: string) {
  return /^(Documents|Archive)\/(article|excerpt)-[a-f0-9]{16}\.txt$/.test(file);
}

// The provider supplies a display name, never a URL or an account credential.
// Keep the opaque handle out of labels, node IDs and diagnostic values.
function remoteDestination(offer: FileState["remoteOffer"]) {
  if (!offer || typeof offer.id !== "string" || !offer.id.trim() || typeof offer.label !== "string") return;
  const label = offer.label.trim();
  if (!label || label.includes(offer.id)) return;
  if (/[:@?#%=\\\p{C}]|\/\/|\b(?:bearer|password|token)\b/iu.test(label)) return;
  return { id: offer.id, label };
}

// A title or notice must not expose the request handle or a private URL.
function publicRemoteText(frame: FileState, text: unknown): text is string {
  return typeof text === "string" && !!text.trim()
    && !/[\\\p{C}]|\/\/|\b(?:https?:|bearer\s+\S|(?:password|token)\s*[:=]|r[0-9a-f]{16}\b)/iu.test(text)
    && ![frame.remoteReview, frame.remoteOffer, frame.remoteCheck, frame.remoteCheckpoint]
      .some(target => target?.id && text.includes(target.id));
}

// Scene values are observable even when the UI only shows a generic error.
function publicReceipt(result: SaveReceipt | undefined, remote: boolean): SaveReceipt | undefined {
  if (!result) return;
  const { status, file, reason, bytes, sha256 } = result;
  if (status === "failed") {
    return reason && failureHelp(reason) ? { status, reason } : { status };
  }
  if (status === "cancelled") return { status };
  if (status !== "saved" && status !== "recovered" && status !== "conflict") return { status: "unknown" };
  const receipt: SaveReceipt = { status };
  if (!remote && typeof file === "string" && /^(Documents|Archive)\/(?:article|excerpt)-[a-f0-9]{16}\.txt$/.test(file)) {
    receipt.file = file;
  }
  if (status !== "conflict") {
    if (typeof bytes === "number" && Number.isSafeInteger(bytes) && bytes >= 0) receipt.bytes = bytes;
    if (typeof sha256 === "string" && /^[a-f0-9]{64}$/.test(sha256)) receipt.sha256 = sha256;
  }
  return receipt;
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
    case "unknown": return "Save unconfirmed. Check the destination before retrying.";
    default: return "";
  }
}

// Scene values are observable too. Only publish receipt fields for this
// outcome and the two fixed failure categories used by save diagnostics.
function receiptValue(result?: SaveReceipt) {
  if (!result) return;
  const { status, file, bytes, sha256, reason } = result;
  switch (status) {
    case "saved":
    case "recovered": return JSON.stringify({ status, file, bytes, sha256 });
    case "conflict": return JSON.stringify({ status, file });
    case "failed":
      return JSON.stringify(reason === "Destination unavailable" || reason === "I/O failure"
        ? { status, reason } : { status });
    case "cancelled": return JSON.stringify({ status });
    default: return JSON.stringify({ status: "unknown" });
  }
}

// A new attempt starts on Board, with no retained write grant.
function recovery(result?: SaveReceipt) {
  if (result?.status === "cancelled") return "To try again, select the item on Board and choose Save as…";
  if (result?.status === "conflict") return "The existing file was not verified. On Board, choose Save as… to try again.";
  if (result?.status !== "failed") return;
  return failureHelp(result.reason) ?? "Check your files first. To try again, select the item on Board and choose Save as…";
}

function failureHelp(reason?: string) {
  switch (reason) {
    case "Destination unavailable":
      return "The folder is unavailable. On Board, choose Save as… and pick a different folder.";
    case "Save access expired or revoked":
      return "This save request expired or was revoked. On Board, select the article and choose Save as… again.";
    case "Save access expired or denied":
    case "Board storage access expired":
    case "Source storage access expired":
      return "Check access in Apps before starting a new save from Board.";
    case "I/O failure":
    case "Library unavailable":
    case "Files storage unavailable":
      return "Check storage space and file access. On Board, choose Save as… to try again.";
    default:
      return undefined;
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
    if (receipt?.status === "failed") return "Export failed";
    return "Save request";
  }
  const total = quantity(task.totalBytes, "byte");
  // Preparation can finish before publication. Only the receipt verifies a save.
  const prepared = task.preparedBytes;
  const progress = prepared !== undefined && Number.isSafeInteger(prepared) && prepared >= 0
    && prepared <= task.totalBytes ? `${prepared} / ${total} prepared` : total;
  return `${phases[task.phase] ?? task.phase}  ·  ${progress}`;
}

function knownSize(value?: number): value is number {
  return value !== undefined && Number.isSafeInteger(value) && value >= 0;
}

function reportedSize(value?: number) {
  return knownSize(value) ? size(value) : "Size unknown";
}

function appSize(storage: StorageInfo | undefined, field: "total_bytes" | "cache_bytes") {
  return storage?.app_sandboxes?.reduce<number | undefined>((total, app) => {
    const bytes = app[field];
    return total !== undefined && knownSize(bytes) ? total + bytes : undefined;
  }, 0);
}

function storageSummary(storage?: StorageInfo) {
  if (!storage) return "";
  const appCount = storage.app_sandboxes?.length ?? 0;
  const homeCount = storage.cavetto_home?.file_count ?? 0;
  return [
    "System · " + reportedSize(storage.system?.total_bytes),
    "App storage · " + reportedSize(appSize(storage, "total_bytes")) + " across " + quantity(appCount, "app"),
    "Cavetto Home · " + reportedSize(storage.cavetto_home?.total_bytes) + " across " + quantity(homeCount, "file"),
  ].join("\n");
}

// Some hosts report only space totals, which include private data and metadata.
function cacheSummary(storage?: StorageInfo) {
  const apps = appSize(storage, "cache_bytes");
  const system = storage?.system?.cache_bytes;
  if (!knownSize(apps) && !knownSize(system)) return "Cache sizes unavailable.\nReopen Files to refresh totals.";
  return `App caches · ${reportedSize(apps)}\nSystem cache · ${reportedSize(system)}`;
}

function size(bytes: number) {
  if (bytes >= 1048576) return (bytes / 1048576).toFixed(1) + " MiB";
  if (bytes >= 1024) return (bytes / 1024).toFixed(1) + " KiB";
  return bytes + " B";
}

start<FileState>({ files: [] }, (state, request) => {
  // Browsing the located file's folder drops the exact match but keeps the
  // return point. Typing replaces both, even if the text is unchanged.
  type Location = { exact: string; key?: string };
  type FileList = { epoch: string | undefined; files: readonly string[] };
  type Results = { scope: Scope; category: Category; nameOnly: boolean; query: string; page: number; list: FileList };
  const [filter, setFilter] = createSignal<string | { target?: Location; from: Results }>("");
  const location = () => {
    const value = filter();
    return typeof value === "string" ? undefined : value.target;
  };
  const query = () => {
    const value = filter();
    return typeof value === "string" ? value : value.target?.exact ?? "";
  };
  const [receiptDetails, setReceiptDetails] = createSignal<string>();
  // Web can consume a one-use grant before its receipt arrives. Linux
  // identifies the actual remote receipt and may still be showing a local
  // result during review, cancellation or a read-only check.
  const [webUploadOrCheck, setWebUploadOrCheck] = createSignal(false);
  const publicResult = createMemo(() => {
    const frame = state();
    const receipt = publicReceipt(frame.receipt, frame.remoteReceipt === true || webUploadOrCheck() || !!frame.remoteCheck);
    const value = receiptValue(receipt);
    return { receipt, value, key: JSON.stringify([frame.task?.id, value]) };
  });
  const receipt = () => publicResult().receipt;
  const saving = () => state().task && state().task?.phase !== "finished";
  // A held press follows progress on one task, never a replacement save.
  const cancellableId = () => {
    const task = state().task;
    return task?.phase === "waiting" || task?.phase === "preparing" ? task.id : undefined;
  };
  const accessTurn = createMemo(() => {
    const frame = state();
    const id = frame.webdavAccess;
    if (!frame.remoteReview && (id === "allow" || id === "revoke")) return { frame, id };
  });
  const check = createMemo(() => {
    const frame = state();
    if (frame.picker || importChoice(frame) || saving() || frame.remoteReview || frame.remoteOffer) return;
    // A native checkpoint belongs to a previous remote save. It can appear
    // beside a local receipt, but that receipt never authorizes the GET.
    if (frame.remoteCheckpoint) {
      if (frame.remoteCheck) return;
      const target = remoteDestination(frame.remoteCheckpoint);
      if (target) return { frame, id: target.id, previous: target.label };
      return;
    }
    // An in-session check requires the original unconfirmed receipt.
    if (frame.receipt?.status !== "unknown") return;
    const grant = remoteDestination(frame.remoteCheck);
    if (grant) return { frame, id: grant.id, previous: undefined };
  });
  // The title can repeat across Save As requests. Without a picker ID, keep
  // presses scoped to the host snapshot that presented these destinations.
  const picker = createMemo(() => {
    const frame = state();
    if (!frame.picker || frame.remoteReview) return;
    return { title: frame.picker, frame };
  });
  type Scope = "All" | "Imports" | "Documents" | "Archive";
  const [scope, setScope] = createSignal<Scope>("All");
  const scopePrefix = createMemo(() => (scope() === "All" ? "" : `${scope()}/`));
  type Category = "All" | "Article" | "Excerpt" | "Image export";
  const [category, setCategory] = createSignal<Category>("All");
  function exportCategory(file: string): Exclude<Category, "All"> | undefined {
    if (/^(Documents|Archive)\/article-[a-f0-9]{16}\.txt$/.test(file)) return "Article";
    if (/^(Documents|Archive)\/excerpt-[a-f0-9]{16}\.txt$/.test(file) ||
        isBookMarkdown(file)) return "Excerpt";
    if (isImagePng(file)) return "Image export";
  }
  const showCategories = createMemo(() => category() !== "All" ||
    (state().files.length > 1 && state().files.some(file => exportCategory(file) !== undefined)));
  const [nameOnly, setNameOnly] = createSignal(false);
  const active = createMemo(() => Boolean(filter()) || nameOnly() || scope() !== "All" || category() !== "All");
  function toggleNameOnly() {
    flush();
    if (!location()) setNameOnly(value => !value);
  }
  const clear = () => {
    setScope("All");
    setCategory("All");
    setNameOnly(false);
    setFilter("");
  };
  const matches = createMemo(() => {
    const value = filter();
    const kind = category();
    const prefix = scopePrefix();
    const q = typeof value === "string" ? searchKey(value.trim()) : "";
    const basename = typeof value === "string" && nameOnly() && !value.includes("/");
    return state().files.filter(file => file.startsWith(prefix) &&
      (kind === "All" || exportCategory(file) === kind) &&
      (typeof value !== "string" && value.target ? file === value.target.exact :
        !q || searchKey(basename ? file.slice(file.lastIndexOf("/") + 1) : file).includes(q)));
  });
  const previewRows = createMemo(() => {
    const frame = state();
    const epoch = frame.filePreviewEpoch;
    if (!epoch || frame.listError) return [];
    const visible = new Set(matches());
    return frame.files.flatMap((file, index) => visible.has(file) &&
      (isHomeTextExport(file) || (frame.fileMarkdownPreview === true && isBookMarkdown(file)) ||
        (frame.filePngPreview === true && isImagePng(file)))
      ? [{file, id: `${epoch}:${index}`}] : []);
  });
  const previewPageSize = 32;
  const previewsFirst = createMemo(() => matches().length > previewPageSize);
  // Linux may publish a listing without a preview epoch. Unrelated status
  // changes preserve its identity, but a failed or replaced list retires it.
  const fileList = createMemo<FileList | undefined>(() => state().listError ? undefined :
    { epoch: state().filePreviewEpoch, files: state().files }, {
    equals: (a, b) => a === b || !!(a && b && a.epoch === b.epoch &&
      (a.epoch || (a.files.length === b.files.length && a.files.every((file, i) => file === b.files[i])))),
  });
  const previewQuery = createMemo(() => ({
    list: fileList(), scope: scope(), filter: filter(), category: category(), nameOnly: nameOnly(),
  }));
  const previewPageCount = createMemo(() => Math.ceil(previewRows().length / previewPageSize));
  type PreviewPage = { query: ReturnType<typeof previewQuery>; page: number; count: number };
  const [previewBinding, setPreviewBinding] = createSignal<PreviewPage>(previous => {
    const query = previewQuery();
    const count = previewPageCount();
    const page = previous?.query === query ? Math.min(previous.page, Math.max(0, count - 1)) : 0;
    return previous?.query === query && previous.page === page && previous.count === count
      ? previous : { query, page, count };
  });
  const previewPageRows = createMemo(() => {
    const start = previewBinding().page * previewPageSize;
    return previewRows().slice(start, start + previewPageSize);
  });
  function turnPreviewPage(binding: PreviewPage, offset: -1 | 1) {
    flush();
    const page = binding.page + offset;
    if (previewBinding() !== binding || page < 0 || page >= binding.count) return;
    setPreviewBinding({ ...binding, page });
  }
  function findFile(target: Location, binding: PreviewPage) {
    const { list, scope, category, filter: current } = binding.query;
    if (!list || previewBinding() !== binding) return;
    const from = typeof current === "string"
      ? { scope, category, nameOnly: binding.query.nameOnly, query: current, page: binding.page, list }
      : current.from;
    if (from.list !== list) return;
    setScope("All");
    setCategory("All");
    setFilter({ target, from });
  }
  const resultsBinding = () => {
    const current = filter();
    if (typeof current === "string" || current.from.list !== fileList()) return;
    return previewBinding();
  };
  function locatedFolder(binding: PreviewPage) {
    const current = binding.query.filter;
    if (typeof current === "string" || !current.target) return;
    const path = current.target.exact;
    if (path.startsWith("Documents/")) return "Documents";
    if (path.startsWith("Archive/")) return "Archive";
  }
  function browseFolder(binding: PreviewPage) {
    flush();
    const current = binding.query.filter;
    const folder = locatedFolder(binding);
    if (typeof current === "string" || !folder || resultsBinding() !== binding) return;
    setScope(folder);
    setCategory("All");
    setFilter({ from: current.from });
  }
  function restoreResults(binding: PreviewPage) {
    flush();
    const current = binding.query.filter;
    if (typeof current === "string" || resultsBinding() !== binding) return;
    const { from } = current;
    setScope(from.scope);
    setCategory(from.category);
    setNameOnly(from.nameOnly);
    setFilter(from.query);
    if (!from.page) return;
    flush();
    const next = previewBinding();
    if (fileList() !== from.list || filter() !== from.query ||
        scope() !== from.scope || category() !== from.category || nameOnly() !== from.nameOnly) return;
    const page = Math.min(from.page, Math.max(0, next.count - 1));
    if (page !== next.page) setPreviewBinding({ ...next, page });
  }
  createEffect(fileList, list => {
    setFilter(value => typeof value !== "string" && value.from.list !== list ? "" : value);
  });
  function PreviewResult() {
    // Download and sharing progress round-trip the same approved preview.
    // A path alone cannot identify a selection, even within one directory.
    type Preview = NonNullable<FileState["filePreview"]> & { owner?: string };
    const selected = createMemo<Preview | undefined>(previous => {
      const { filePreview, filePreviewEpoch, fileDownload, fileSharing } = state();
      if (!filePreview) return;
      const { file, text, image, closeId } = filePreview;
      if (image !== undefined && (!isImagePng(file) || !image.startsWith("data:image/png;base64,"))) return;
      if (!filePreviewEpoch || !(fileDownload || fileSharing?.selection)) return { file, text, image, closeId };
      const owner = JSON.stringify([filePreviewEpoch, fileDownload, fileSharing?.generation,
        fileSharing?.blocked, fileSharing?.selection]);
      return previous?.owner === owner && previous.file === file && previous.text === text &&
        previous.image === image && previous.closeId === closeId
        ? previous : { file, text, image, closeId, owner };
    });
    return (
      <>
        <Show when={state().filePreviewCancelId} keyed>{id => (
          <Action id={`file-preview-close-${id}`} quiet onClick={() => {
            flush();
            if (state().filePreviewCancelId === id) request("close_home_preview", {id});
          }}>Cancel PNG preview</Action>
        )}</Show>
        <Show when={state().filePreviewStatus}>
          <label id="file-preview-status" role="status">{state().filePreviewStatus}</label>
        </Show>
        <Show when={state().fileSharing} keyed>{sharing => (
          <column gap={6} minWidth={0}>
            <Show when={filesBoardMessage(sharing.receipt) ?? sharing.status} keyed>
              {message => <label id="files-board-sharing-status" role="status">{message}</label>}
            </Show>
            <Show when={!sharing.blocked && sharing.selection && sharing.shared} keyed>{id => (
              <Action id={`files-open-board-${id}`} compact onClick={() => {
                flush();
                if (state().fileSharing === sharing) request("open_shared_text", { id });
              }}>Open shared text on Board</Action>
            )}</Show>
            <Action id="files-board-sharing-policy" compact quiet onClick={() => {
              flush();
              const current = state().fileSharing;
              if (current === sharing && current.generation === sharing.generation) {
                request("set_files_board_sharing", {generation:sharing.generation});
              }
            }}>{sharing.blocked ? "Enable Board sharing prompts" : "Block Files sharing with Board"}</Action>
          </column>
        )}</Show>
        <Show when={selected()} keyed>{preview => {
          let mounted = true;
          onCleanup(() => { mounted = false; });
          function currentPreview() {
            flush();
            if (mounted && selected() === preview) return state();
          }
          return <column id="file-preview" gap={8} minWidth={0}>
            <Heading level={3}>Read-only preview</Heading>
            <label id="file-preview-path" selectable>{preview.file}</label>
            <row gap={8} flexWrap={true}>
              <Show when={isHomeTextExport(preview.file) && state().fileSharing?.selection} keyed>{id => (
                <Action id={`files-share-board-${id}`} onClick={() => {
                  if (currentPreview()?.fileSharing?.selection === id) request("share_home_export", {id});
                }}>Share to Board…</Action>
              )}</Show>
              <Show when={state().fileDownload} keyed>{id => (
                <Action id={`files-download-${id}`} onClick={() => {
                  if (currentPreview()?.fileDownload === id) request("download_home_preview", {id});
                }}>{preview.image ? "Download full PNG…" : "Download preview…"}</Action>
              )}</Show>
              <Show when={!!fileList()?.epoch && state().files.includes(preview.file) && previewBinding()} keyed>{binding => (
                <Action id="file-preview-locate" quiet onClick={() => {
                  if (currentPreview()) findFile({ exact: preview.file }, binding);
                }}>Show this file</Action>
              )}</Show>
              <Action id={preview.closeId ? `file-preview-close-${preview.closeId}` : "file-preview-close"} quiet onClick={() => {
                if (!currentPreview()) return;
                if (preview.closeId) request("close_home_preview", {id:preview.closeId});
                else request("close_home_preview");
              }}>Close preview</Action>
            </row>
            <Show when={preview.image} keyed fallback={
              <label id="file-preview-text" selectable width="full">{preview.text}</label>
            }>{src => <image id="file-preview-image" src={src} alt="PNG preview" width="full" height={240} fit="contain" />}</Show>
          </column>;
        }}</Show>
      </>
    );
  }
  function HomeReview() {
    return <Show when={state().fileHomeReview && state()} keyed>{frame => {
      const review = frame.fileHomeReview;
      if (!review) return null;
      const { id, step, file } = review;
      if (typeof id !== "string" || !id.trim() || (step !== "read" && step !== "share")) return null;
      const validFile = typeof file === "string" && isHomeTextExport(file)
        && frame.files.includes(file) && !frame.listError && !!frame.filePreviewEpoch
        && (step === "read" || (frame.filePreview?.file === file
          && !!frame.fileSharing?.selection && !frame.fileSharing.blocked));
      const [settled, setSettled] = createSignal(false);
      let mounted = true;
      let consumed = false;
      onCleanup(() => { mounted = false; });
      const finish = (action: "home_confirm" | "home_dismiss") => {
        flush();
        if (!mounted || consumed || state() !== frame || state().fileHomeReview !== review ||
            review.id !== id || review.step !== step || review.file !== file) return;
        if (action === "home_confirm" && (!validFile || saving() || importChoice(frame) ||
            frame.picker || frame.remoteReview || !frame.files.includes(file) ||
            (step === "share" && (frame.filePreview?.file !== file ||
              !frame.fileSharing?.selection || frame.fileSharing.blocked)))) return;
        consumed = true;
        setSettled(true);
        request(action, { id });
      };
      return (
        <column id="file-home-review"
          gap={10} background={theme().group} padding={12} radius={10} minWidth={0}>
          <Heading level={3}>{step === "read" ? "Read from Cavetto Home?" : "Share with Board?"}</Heading>
          <Show when={validFile}>
            <label width="full" color={theme().ink}>{file}</label>
          </Show>
          <label width="full" color={theme().muted} fontSize={13}>
            {!validFile ? "File details are unavailable. Cancel and select the file again."
              : step === "read" ? "Allow Files to read this file once for a read-only preview."
                : "Board will keep a separate copy of the previewed text. Blocking future shares keeps this copy."}
          </label>
          <row flexWrap={true} gap={6}>
            <Action id="file-home-confirm" primary disabled={settled() || !validFile}
              onClick={() => finish("home_confirm")}>
              {step === "read" ? "Allow once" : "Share once"}
            </Action>
            <Action id="file-home-dismiss" quiet disabled={settled()}
              onClick={() => finish("home_dismiss")}>Cancel</Action>
          </row>
        </column>
      );
    }}</Show>;
  }
  function RemoteReview() {
    return <Show when={state().remoteReview && state()} keyed>{frame => {
      const review = frame.remoteReview;
      if (!review) return null;
      const target = remoteDestination(review);
      const { step, title, name, bytes } = review;
      if (!target || (step !== "update" && step !== "allow" && step !== "upload")) return null;
      const { id, label } = target;
      const complete = publicRemoteText(frame, title)
        && typeof name === "string" && /^article-[a-f0-9]{16}\.txt$/.test(name) && !name.includes(id)
        && typeof bytes === "number" && Number.isSafeInteger(bytes) && bytes > 0 && bytes <= MAX_ARTICLE_BYTES;
      const [settled, setSettled] = createSignal(false);
      const unavailable = step === "upload" && !complete;
      const finish = (action: "remote_confirm" | "remote_dismiss") => {
        flush();
        if (settled() || state() !== frame || state().remoteReview !== review ||
            review.step !== step || review.id !== id || remoteDestination(review)?.label !== label) return;
        if (step === "upload" && (review.title !== title || review.name !== name || !Object.is(review.bytes, bytes))) return;
        if (action === "remote_confirm" && (unavailable || saving() || importChoice(frame))) return;
        setSettled(true);
        request(action, { id });
      };
      return (
        <column gap={10} background={theme().group} padding={12} radius={10} minWidth={0}>
          <Heading level={3}>{"WebDAV · " + label}</Heading>
          <Show when={step === "upload" && complete}>
            <label width="full" color={theme().ink}>{"“" + title + "”"}</label>
            <label width="full" color={theme().ink}>{"Public filename · " + name}</label>
            <label width="full" color={theme().muted} fontSize={13}>{bytes + " bytes"}</label>
          </Show>
          <label width="full" color={theme().muted} fontSize={13}>
            {step === "update"
              ? "Update Files to use WebDAV. This does not connect to the folder. Review Board access again after the update."
              : step === "allow"
                ? "Allow access for this session. Files sends no login credentials and asks before each upload."
                : unavailable
                  ? "Upload details are unavailable. Cancel and choose the article again."
                  : "Create this file and read it back to verify the contents. The filename comes from the content digest. Existing files stay unchanged."}
          </label>
          <row flexWrap={true} gap={6}>
            <Action id="file-remote-confirm" primary disabled={settled() || unavailable || !!saving() || !!importChoice(frame)}
              onClick={() => finish("remote_confirm")}>
              {step === "update" ? "Update Files" : step === "allow" ? "Allow for this session" : "Upload and verify"}
            </Action>
            <Action id="file-remote-dismiss" quiet disabled={settled()} onClick={() => finish("remote_dismiss")}>
              {step === "upload" ? "Cancel upload" : "Back"}
            </Action>
          </row>
        </column>
      );
    }}</Show>;
  }
  function PreviewActions() {
    return (
      <Show when={previewBinding().count > 0 && previewBinding()} keyed>{binding => (
        <>
          <Show when={binding.count > 1}>
            <row gap={8} align="center" flexWrap={true}>
              <Show when={binding.page > 0}>
                <Action compact id="file-page-previous" onClick={() => turnPreviewPage(binding, -1)}>Previous</Action>
              </Show>
              <label id="file-page-number" color={theme().muted}>{`Page ${binding.page + 1} of ${binding.count}`}</label>
              <Show when={binding.page + 1 < binding.count}>
                <Action compact id="file-page-next" onClick={() => turnPreviewPage(binding, 1)}>Next</Action>
              </Show>
            </row>
          </Show>
          <For each={previewPageRows()} keyed={row => row.id}>{row => (
            <Action id={`file-preview-${row().id}`} quiet onClick={() => {
              const { id, file } = row();
              flush();
              if (previewBinding() !== binding || !previewPageRows().some(item => item.id === id && item.file === file)) return;
              request("preview_home_export", {id});
            }}>
              {`Preview ${row().file}`}
            </Action>
          )}</For>
        </>
      )}</Show>
    );
  }
  const listing = () => state().listError || matches().join("\n") || (active() ? "" : "No saved files yet.");
  // A different task can publish identical receipt fields. Track both the
  // task and the exact public value already emitted on the status node.
  const receiptKey = createMemo(() => publicResult().key);
  createEffect(receiptKey, (key, previous) => {
    if (key === previous) return;
    setReceiptDetails(undefined);
    setFilter(value => typeof value !== "string" && value.target?.key !== undefined && value.target.key !== key ? "" : value);
  });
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
  function locate(key: string, binding: PreviewPage) {
    flush();
    if (!expanded() || receiptKey() !== key) return;
    const path = receiptPath();
    if (!path || !listed() || state().listError) return;
    findFile({ exact: path, key }, binding);
  }
  return (
    <column id="files" data-files-local-check="reopen" minWidth={0} gap={14} flexShrink={0} width="full">
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>Files</Heading>
        <Show when={state().backend}>
          <label id="file-storage" color={theme().muted} fontSize={13}>{"Browser library · " + state().backend}</label>
        </Show>
      </row>
      <Show when={accessTurn()} keyed>
        {access => (
          <Action id="file-webdav-access" onClick={() => {
            flush();
            if (state() === access.frame && accessTurn() === access) request("webdav_access", { id: access.id });
          }}>
            {access.id === "allow" ? "Choose WebDAV folder" : "Revoke WebDAV access"}
          </Action>
        )}
      </Show>
      <HomeReview />
      <RemoteReview />
      <Show when={publicRemoteText(state(), state().remoteNotice) && state().remoteNotice} keyed>
        {notice => <label id="file-remote-notice" role="status" width="full" color={theme().muted}>{notice}</label>}
      </Show>
      <Show when={picker()} keyed>
        {current => {
          const offer = remoteDestination(current.frame.remoteOffer);
          const reviewRequired = current.frame.remoteOffer?.reviewRequired === true;
          const [step, setStep] = createSignal<"choose" | "review" | "pending">("choose");
          let settled = false;
          function currentRequest() {
            // Solid batches writes. A replacement state or Back can arrive
            // before the tick that removes a queued press's original target.
            flush();
            return !settled && state() === current.frame && step() !== "pending";
          }
          function finish(action: "documents" | "archive" | "cancel" | "save_remote") {
            if (!currentRequest()) return;
            if (action === "save_remote" && (!offer || step() !== "review")) return;
            if ((action === "documents" || action === "archive") && step() !== "choose") return;
            // Close the current frame synchronously, including local saves.
            // A queued old confirmation cannot become a choice in a new request.
            settled = true;
            setStep("pending");
            if (action === "save_remote") {
              if (!reviewRequired) setWebUploadOrCheck(true);
              request("save_remote", { id: offer!.id });
            } else {
              if (action !== "cancel") setWebUploadOrCheck(false);
              request(action);
            }
          }
          function prompt() {
            if (step() === "pending") return "Waiting for Files…";
            if (!offer) return "WebDAV is unavailable for this save.";
            if (step() === "review" && reviewRequired) return "Review the filename and size before uploading to WebDAV · " + offer.label;
            if (step() === "review") return "Upload a copy to WebDAV · " + offer.label + "?";
            return "Choose Cavetto Home or WebDAV.";
          }
          return (
            <column id="save-picker" focusScope={true} focusable={true} tabIndex={-1}
              onDismiss={() => finish("cancel")}
              gap={10} background={theme().group} padding={12} radius={10} minWidth={0}>
              <Heading id="picker-title" level={3}>{"Save “" + current.title + "”" + (offer ? "" : " in Cavetto Home")}</Heading>
              <label id="save-destination-scope" role="status" width="full" color={theme().muted} fontSize={13}>
                {prompt()}
              </label>
              <Show when={step() === "choose" && offer} keyed>
                {target => (
                  <Action id="save-remote" fullWidth onClick={() => { if (currentRequest()) setStep("review"); }}>
                    {"WebDAV · " + target.label}
                  </Action>
                )}
              </Show>
              <Show when={step() === "review"}>
                <Action id="save-remote-back" fullWidth onClick={() => { if (currentRequest()) setStep("choose"); }}>
                  Back to destinations
                </Action>
              </Show>
              <row flexWrap={true} gap={6}>
                <Show when={step() === "choose"}>
                  <Action id="save-documents" primary onClick={() => finish("documents")}>Documents</Action>
                  <Action id="save-archive" onClick={() => finish("archive")}>Archive</Action>
                </Show>
                <Show when={step() === "review"}>
                  <Action id="save-remote-confirm" primary onClick={() => finish("save_remote")}>
                    {reviewRequired ? "Review upload details" : "Confirm upload"}
                  </Action>
                </Show>
                <Show when={step() !== "pending"}>
                  <Action id="save-cancel" quiet onClick={() => finish("cancel")}>Cancel</Action>
                </Show>
              </row>
            </column>
          );
        }}
      </Show>
      <Show when={state().task}>
        <row gap={10} align="center" flexWrap={true}>
          <label id="file-task" color={theme().muted}
            value={JSON.stringify(state().task, ["id", "revision", "phase", "preparedBytes", "totalBytes"])}>
            {taskText(state())}
          </label>
          <Show when={cancellableId()} keyed>
            {id => (
              <Action id="save-stop" onClick={() => {
                flush();
                if (cancellableId() === id) request("stop", { id });
              }}>Cancel save</Action>
            )}
          </Show>
        </row>
      </Show>
      <Show when={receipt()}>
        <column gap={8} minWidth={0}>
          <row align="center" flexWrap={true} gap={10}>
            <label id="file-receipt" role="status" value={publicResult().value}
              width={receipt()?.status === "saved" ? undefined : "full"} minWidth={0}
              color={receipt()?.status === "saved" ? theme().good : theme().ink}>{detail(receipt())}</label>
            <Show when={hasDetails() && receiptKey()} keyed>{key => (
              <Action id="file-receipt-toggle" compact quiet onClick={() => {
                flush();
                if (hasDetails() && receiptKey() === key) setReceiptDetails(expanded() ? undefined : key);
              }}>
                {expanded() ? "Hide receipt" : "Show receipt"}
              </Action>
            )}</Show>
          </row>
          <Show when={!saving() && !state().picker && recovery(receipt())}>
            <label id="file-recovery" width="full" fontSize={13} color={theme().muted}>{recovery(receipt())}</label>
          </Show>
          <Show when={expanded() && receiptKey()} keyed>{key => (
            <column gap={8} radius={9} padding={10} background={theme().group}>
              <FileReceiptDetails receiptKey={key} receiptValue={publicResult().value} />
              <Show when={receiptPath() && !state().listError}>
                <Show when={listed()} fallback={
                  <label role="status" color={theme().warn} fontSize={13}>This path is no longer listed in Home.</label>
                }>
                  <row gap={8} flexWrap={true}>
                    <Show when={previewBinding()} keyed>{binding => (
                      <Action id="file-receipt-locate" compact onClick={() => locate(key, binding)}>Find in Home</Action>
                    )}</Show>
                  </row>
                  <Show when={receipt()?.status === "conflict" || receiptPath()?.includes("/article-") || receiptPath()?.includes("/excerpt-")}>
                    <label color={theme().muted} fontSize={13}>
                      {receipt()?.status === "conflict"
                        ? "The existing file was not verified. Check its contents before using it."
                        : "Open Books and choose Saved articles & excerpts to import this copy, or find it on your shelf."}
                    </label>
                  </Show>
                </Show>
              </Show>
            </column>
          )}</Show>
        </column>
      </Show>
      <Show when={check()} keyed>
        {current => {
          const [pending, setPending] = createSignal(false);
          function verify() {
            flush();
            if (state() !== current.frame || pending()) return;
            setPending(true);
            if (!current.previous && current.frame.remoteReceipt !== true) setWebUploadOrCheck(true);
            request("check_remote", { id: current.id });
          }
          return <>
            <Show when={current.previous} keyed>{label => (
              <label width="full" color={theme().muted}>
                {"Previous WebDAV save · " + label + ". Read the remote copy to check its contents. Nothing will be uploaded."}
              </label>
            )}</Show>
            <Action id="file-check-remote" disabled={pending()} onClick={verify}>Check remote copy</Action>
          </>;
        }}
      </Show>
      <row minWidth={0} gap={14} flexWrap={true} align="start">
        <column width={306} minWidth={0} flexGrow={2} flexShrink={1} gap={10}>
          <Heading level={2}>Cavetto Home</Heading>
          <Show when={!state().picker && !saving()
            && (state().canImportFiles || state().canOpenHome || state().importStatus || importChoice(state()))}>
            <column id="files-library" gap={8} minWidth={0}>
              <Show when={importChoice(state())} keyed fallback={
                <row gap={8} flexWrap={true}>
                  <Show when={state().canImportFiles}>
                    <Action id="files-import" primary onClick={() => request("import_files")}>Import a file…</Action>
                  </Show>
                  <Show when={state().canOpenHome}>
                    <Action id="files-open-home" onClick={() => request("open_home_folder")}>Open folder</Action>
                  </Show>
                </row>
              }>
                {choice => (
                  <Action id="files-cancel-import" onClick={() => {
                    flush();
                    if (importChoice(state()) === choice) {
                      request("cancel_import", typeof choice === "string" ? { id: choice } : undefined);
                    }
                  }}>Cancel selection</Action>
                )}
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
              <Show when={resultsBinding()} keyed>{binding => <>
                <Show when={locatedFolder(binding)} keyed>{folder => (
                  <Action compact id="file-browse-folder" onClick={() => browseFolder(binding)}>Browse {folder}</Action>
                )}</Show>
                <Action compact quiet id="file-return-results" onClick={() => restoreResults(binding)}>Back to results</Action>
              </>}</Show>
            </row>
            <Show when={showCategories()}>
              <row flexWrap={true} gap={6}>
                <Action compact id="file-category-all" primary={category() === "All"} onClick={() => setCategory("All")}>All categories</Action>
                <Action compact id="file-category-article" primary={category() === "Article"} onClick={() => setCategory("Article")}>Article</Action>
                <Action compact id="file-category-excerpt" primary={category() === "Excerpt"} onClick={() => setCategory("Excerpt")}>Excerpt</Action>
                <Action compact id="file-category-image" primary={category() === "Image export"} onClick={() => setCategory("Image export")}>Image export</Action>
              </row>
            </Show>
            <Input id="file-search" name="Find files" theme={theme().name} placeholder="Filter by name"
              value={query()} onInput={value => setFilter(value)} />
            <Show when={!location()}>
              <row flexWrap={true} gap={6}>
                <Action compact id="file-search-name-only" primary={nameOnly()}
                  onClick={toggleNameOnly}>File name only</Action>
                <Show when={nameOnly() && query().includes("/")}>
                  <label color={theme().muted} fontSize={13}>Matching the relative path</label>
                </Show>
              </row>
            </Show>
            <Show when={active()}>
              <FilterSummary id="file" count={matches().length} onClear={clear} />
            </Show>
          </Show>
          <Show when={previewsFirst()}><PreviewActions /><PreviewResult /></Show>
          <label id="file-list" selectable={!state().listError && matches().length > 0}
            width="full" color={state().listError ? theme().bad : theme().ink}>{listing()}</label>
          <Show when={!previewsFirst()}><PreviewActions /><PreviewResult /></Show>
        </column>
        <Show when={state().storage && !state().storageError}>
          <column id="storage-spaces-panel" width={232} minWidth={0} flexGrow={1} flexShrink={1}
            padding={12} radius={12} gap={10} background={theme().group}>
            <Heading level={3}>Storage</Heading>
            <Show when={state()} keyed>
              {frame => {
                // A failed cleanup can remove some files without returning fresh totals.
                const [requested, setRequested] = createSignal(false);
                function clean() {
                  flush();
                  if (state() !== frame || saving() || requested()) return;
                  setRequested(true);
                  request("cleanup_caches");
                }
                return (
                  <>
                    <Show when={!requested()}>
                      <label id="storage-spaces-summary" value={JSON.stringify(frame.storage)} color={theme().ink} fontSize={13}>
                        {storageSummary(frame.storage)}
                      </label>
                    </Show>
                    <label id="storage-sync-status" color={theme().muted} fontSize={13}>
                      {frame.storage?.host_directory_sync_supported ? "Host sync: On" : "Host sync: Unsupported"}
                    </label>
                    <label id="storage-cache-summary" role="status" color={theme().ink} fontSize={13}>
                      {requested() ? "Cleanup unconfirmed.\nReopen Files to refresh." : cacheSummary(frame.storage)}
                    </label>
                    <Action id="storage-cleanup-caches" disabled={!!saving() || requested()} quiet
                      onClick={clean}>Clear all caches</Action>
                  </>
                );
              }}
            </Show>
          </column>
        </Show>
        <Show when={state().storageError}>
          <label id="storage-error" color={theme().bad}>{state().storageError}</label>
        </Show>
      </row>
    </column>
  );
}, {
  files_home_protocol: () => ({ version: 1 }),
  files_webdav_protocol: () => ({ version: 1 }),
  files_webdav: filesWebDAVPlan,
});
