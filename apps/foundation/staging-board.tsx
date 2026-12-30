// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import { start, Heading, Action, theme } from "./app.tsx";
import { WorkList } from "./work-list.tsx";
import { Input } from "../../packages/ui-kit/solid/index.js";
import type { BoardCursor, BoardListProjection } from "./board-list.ts";
import { BOARD_QUERY_LIMIT, BoardList } from "./board-list.ts";
import { BoardArticleEditor, type BoardArticleEdit } from "./board-article-editor.tsx";
import { BoardDocumentTransport } from "./board-document-transport.ts";
import { boardImageIndex } from "./board-image-index.ts";
import { boardFileText, sharedTextRows, type FilesTextSnapshot } from "./board-files-share-receiver.ts";
import type {HistoryTextSnapshot} from "./history-item-sender.ts";
import { For, Show, createEffect, createMemo, createSignal, flush } from "solid-js";

interface BoardItem {
  id: string;
  title: string;
  canRead?: boolean;
  canSave?: boolean;
  kind?: "article" | "excerpt";
  chapter?: string;
  passage?: number;
  metadataTruncated?: boolean;
}

type SharedSnapshot =
  | {kind:"image-item"; snapshotId:string; preview:string; bytes:number}
  | (HistoryTextSnapshot & {snapshotId:string});

function sameSnapshot(before?: SharedSnapshot, next?: SharedSnapshot) {
  if (before === next) return true;
  if (!before || !next || before.snapshotId !== next.snapshotId) return false;
  if (before.kind === "image-item") {
    return next.kind === before.kind && before.bytes === next.bytes && before.preview === next.preview;
  }
  if (next.kind !== before.kind || before.text !== next.text) return false;
  const a = before.source;
  const b = next.source;
  return a.sourceId === b.sourceId && a.itemId === b.itemId && a.objectVersion === b.objectVersion &&
    a.capturedAt === b.capturedAt && a.ownerId === b.ownerId && a.state === b.state;
}

interface BoardState {
  items: BoardItem[];
  view?: BoardListProjection;
  saveBlocked?: boolean;
  unavailable?: boolean;
  storageDenied?: boolean;
  displayError?: string;
  articleEdit?: BoardArticleEdit;
  fileSnapshots?: readonly unknown[];
  fileSnapshotError?: string;
  fileSnapshotFocus?: string;
  fileSnapshotEpoch?: string;
  fileSnapshotRemoval?: { id: string; token: string };
  fileSnapshotRemovalStatus?: "removed" | "changed" | "failed";
  boardImages?: readonly string[];
  boardHistory?: readonly string[];
  boardSnapshot?: SharedSnapshot;
  boardItemError?: string;
  boardListErrors?: Partial<Record<SharedSnapshot["kind"], "failed" | "denied">>;
  boardItemReadError?: "missing" | "changed" | "denied" | "failed" | "limit";
  boardItemEpoch?: string;
  boardItemRemoval?: { kind: SharedSnapshot["kind"]; id: string; token: string };
  boardItemRemovalStatus?: "removed" | "changed" | "missing" | "denied" | "gesture" | "failed";
  excerpt?: {id:string; offset:number; next:number; total:number; text:string};
}

const documents = new BoardDocumentTransport(new BoardList());
let windowSequence=0;

start<BoardState>({ items: [] }, (incoming, request, hasPending) => {
  // The host drains a single request. Preserve the first write in the batch.
  function writePending() {
    return hasPending("board_save_edit") || hasPending("remove") || hasPending("save_as") ||
      hasPending("review_shared_text_removal") || hasPending("confirm_shared_text_removal") ||
      hasPending("cancel_shared_text_removal") || hasPending("review_board_item_removal") ||
      hasPending("confirm_board_item_removal") || hasPending("cancel_board_item_removal");
  }
  function beforeBoardAction() {
    flush();
    return !writePending();
  }
  const [state]=createSignal<BoardState>(previous=>{
    const next=incoming();
    // A storage denial takes precedence over any cached list and its cursor.
    if (next.storageDenied) return { items: [], unavailable: true, storageDenied: true, saveBlocked: true };
    const before=previous?.view;
    const after=next.view;
    if(before && after && before.cursor.generation===after.cursor.generation &&
      (after.cursor.data<before.cursor.data || (after.cursor.data===before.cursor.data &&
        (after.cursor.view<before.cursor.view || (after.cursor.view===before.cursor.view && after.sequence<before.sequence))))) return previous;
    return next;
  });
  // A normal provider refresh clones the same snapshots. Keep the rendered
  // text and its selection until the content, owner or ordered rows change.
  type OpenItem = { value: SharedSnapshot; epoch: string | undefined };
  const openSnapshot = createMemo<OpenItem | undefined>(previous => {
    const frame = state();
    const {boardSnapshot:value, boardItemEpoch:epoch, boardItemRemovalStatus:status} = frame;
    if (!value || frame.boardListErrors?.[value.kind] === "denied" ||
        (frame.boardItemReadError && frame.boardItemReadError !== "failed") ||
        (status && status !== "failed" && status !== "gesture")) return;
    // A temporary listing failure may still carry our last verified preview.
    // A successful listing without the ID retires that selection.
    const ids = value.kind === "image-item" ? frame.boardImages : frame.boardHistory;
    if (ids && !ids.includes(value.snapshotId)) return;
    return previous && previous.epoch === epoch && sameSnapshot(previous.value, value) ? previous : {value, epoch};
  });
  type SharedFileRow = FilesTextSnapshot & { epoch: string | undefined };
  const sharedFiles = createMemo<readonly SharedFileRow[]>(previous => {
    const { fileSnapshots, fileSnapshotEpoch: epoch } = state();
    const rows = sharedTextRows(Array.isArray(fileSnapshots) ? fileSnapshots : []);
    return previous && previous.length === rows.length &&
      previous.every((row, i) => row.epoch === epoch && row.snapshotId === rows[i]?.snapshotId && row.text === rows[i]?.text)
      ? previous : rows.map(row => ({ ...row, epoch }));
  });
  const [selectedSharedFile, selectSharedFile] = createSignal<SharedFileRow | undefined>(previous => {
    const files = sharedFiles();
    const { fileSnapshotFocus, fileSnapshotError } = state();
    if (fileSnapshotError) return;
    if (fileSnapshotFocus) {
      const opened = files.find(row => row.snapshotId === fileSnapshotFocus);
      return opened && { ...opened };
    }
    return previous && files.some(row => row.epoch === previous.epoch &&
      row.snapshotId === previous.snapshotId && row.text === previous.text)
      ? previous : undefined;
  });
  type RemovalTarget = { row: FilesTextSnapshot | SharedSnapshot; epoch: string; ordinal: number };
  const itemRemovalTarget = createMemo<RemovalTarget | undefined>(previous => {
    const opened = openSnapshot();
    if (!opened || typeof opened.epoch !== "string" || !opened.epoch) return;
    const {value:row, epoch} = opened;
    const ids = row.kind === "image-item" ? state().boardImages : state().boardHistory;
    if (state().boardListErrors?.[row.kind] || !ids || ids.filter(id => id === row.snapshotId).length !== 1) return;
    const ordinal = ids.indexOf(row.snapshotId) + 1;
    return previous?.row === row && previous.epoch === epoch && previous.ordinal === ordinal
      ? previous : { row, epoch, ordinal };
  });
  const removalTarget = createMemo<RemovalTarget | undefined>(previous => {
    const row = selectedSharedFile();
    const {fileSnapshotEpoch:epoch, fileSnapshots} = state();
    if (!row || row.epoch !== epoch || typeof epoch !== "string" || !epoch || !Array.isArray(fileSnapshots)) return;
    // Legacy documents can contain duplicates that render as a single
    // numbered row. Never offer a destructive action for an ambiguous ID.
    const matches = fileSnapshots.filter(value => value && typeof value === "object" &&
      "snapshotId" in value && value.snapshotId === row.snapshotId);
    if (matches.length !== 1) return;
    const ordinal = sharedFiles().findIndex(item => item.snapshotId === row.snapshotId && item.text === row.text) + 1;
    if (!ordinal) return;
    return previous?.row === row && previous.epoch === epoch && previous.ordinal === ordinal
      ? previous : { row, epoch, ordinal };
  });
  function itemError() {
    const frame = state();
    switch (frame.boardItemReadError) {
      case "missing": return "This copy is no longer on Board.";
      case "denied": return "Board no longer has access to this copy.";
      case "failed": return "Could not read this copy. Open it again to retry.";
      case "changed": return "This copy changed. Open the current item on Board to review it.";
      case "limit": return "This shared item exceeds the display limit.";
    }
    const images = frame.boardListErrors?.["image-item"];
    const history = frame.boardListErrors?.["history-text"];
    if (images || history) {
      const group = images && history ? "shared items" : images ? "shared images" : "shared history";
      return images === "denied" || history === "denied"
        ? "Board could not access " + group + "."
        : "Could not list " + group + ". Reopen Board to retry.";
    }
    return frame.boardItemError;
  }
  const removalStatus = (item = false) => {
    switch (item ? state().boardItemRemovalStatus : state().fileSnapshotRemovalStatus) {
      case "removed": return item ? "Copy removed from Board. The source is unchanged." :
        "Shared text removed from Board. The original file is unchanged.";
      case "missing": return "This copy is no longer on Board.";
      case "denied": return "Removal needs access to the current Board. Open the copy again to review it.";
      case "gesture": return "Choose Remove this copy directly in Board to review it again.";
      case "changed": return "Shared items changed. Check the copy on Board before trying again.";
      case "failed": return "Could not confirm removal. Check Board before trying again.";
    }
  };
  function RemovalActions(target: RemovalTarget) {
    const {kind, snapshotId:id} = target.row;
    const file = kind === "file-text";
    const current = file ? removalTarget : itemRemovalTarget;
    const button = file ? "board-file-remove" : "board-item-remove";
    const subject = file ? "shared text" : kind === "image-item" ? "shared image" : "history item";
    const ref = file ? { id } : { id, kind };
    const actions = file
      ? {review:"review_shared_text_removal", cancel:"cancel_shared_text_removal", confirm:"confirm_shared_text_removal"}
      : {review:"review_board_item_removal", cancel:"cancel_board_item_removal", confirm:"confirm_board_item_removal"};
    const permit = () => {
      if (file) return state().fileSnapshotRemoval;
      const pending = state().boardItemRemoval;
      return pending?.kind === kind ? pending : undefined;
    };
    // Opening a row again, even with identical text, starts a new review.
    // A token already visible before this click cannot authorize it.
    const [review, setReview] = createSignal<{ previous: string | undefined }>();
    function begin() {
      if (!beforeBoardAction() || current() !== target || confirmation()) return;
      setReview({ previous: permit()?.token });
      request(actions.review, { ...ref, epoch: target.epoch });
    }
    function confirmation() {
      const pending = permit();
      const started = review();
      if (started && pending?.id === id && typeof pending.token === "string" &&
          pending.token && pending.token !== started.previous) return pending.token;
    }
    function finish(action: "confirm" | "cancel", token: string) {
      if (!beforeBoardAction() || current() !== target || confirmation() !== token) return;
      setReview(undefined);
      request(actions[action], { ...ref, token });
    }
    return (
      <Show when={confirmation()} keyed fallback={
        <Action id={button} quiet onClick={begin}>Remove this copy…</Action>
      }>
        {token => <column gap={8} minWidth={0}>
          <label role="status" width="full">
            {"Remove " + subject + " " + target.ordinal + " from Board? " +
              (file ? "The original file will stay in Files." : "The source will stay unchanged.")}
          </label>
          <row gap={8} flexWrap={true}>
            <Action id={button + "-cancel"} onClick={() => finish("cancel", token)}>Cancel</Action>
            <Action id={button + "-confirm"} danger onClick={() => finish("confirm", token)}>Remove copy</Action>
          </row>
        </column>}
      </Show>
    );
  }
  const [query,setQuery]=createSignal("");
  // A view echo keeps the same editor. A different collection retires its
  // callbacks, including input that was queued before the UI Kit flushed.
  const querySource = (cursor?: BoardCursor) => cursor && JSON.stringify([cursor.generation, cursor.data]);
  let pendingQuery=0;
  let pendingQueryData:string | undefined;
  const sequence=()=>{windowSequence=Math.max(windowSequence,state().view?.sequence ?? 0)+1;return windowSequence;};
  const windowRequest=(intent:Record<string,unknown>,cursor=state().view?.cursor)=>{
    if (!cursor) return;
    const next=sequence();
    if(intent.kind === "query") {pendingQuery=next;pendingQueryData=querySource(cursor);}
    request("board_window",{intent:{...intent,cursor,sequence:next}});
  };
  createEffect(()=>state().view,view=>{
    // Withdrawing the view can drop an in-flight query without changing the document.
    if (!view || view.sequence >= pendingQuery ||
      (pendingQueryData !== undefined && pendingQueryData !== querySource(view.cursor))) {
      pendingQuery = 0;
      pendingQueryData = undefined;
      setQuery(view?.query ?? "");
    }
  });
  const boundRequest=(action:string,data:Record<string,unknown>,cursor?:BoardCursor)=>{
    request(action,{...data,...(cursor ? {boardCursor:cursor,boardSequence:sequence()} : {})});
  };
  const mixedRows = createMemo(() => {
    const { items } = state();
    return items.some(entry => entry.kind === "article") && items.some(entry => entry.kind === "excerpt");
  });
  const rowTitle = (entry: BoardItem) => {
    const characters = Array.from(entry.title);
    const title = characters.length > 38 ? characters.slice(0, 37).join("") + "…" : entry.title;
    if (!mixedRows() || !entry.kind) return title;
    return (entry.kind === "article" ? "Article" : "Excerpt") + " · " + title;
  };
  const total=()=>state().view?.total ?? state().items.length;
  const [titles, setTitles] = createSignal(false);
  // A drain may coalesce clicks, and a failed read leaves the current part in
  // place. Remember boundaries supplied by the provider, not the click count.
  let excerptHistory: {id: string; previous: Map<number, number>} | undefined;
  const [selection, setSelection] = createSignal<{ first?: string; id: string; paged?:boolean } | undefined>(previous => {
    const { items, unavailable, view } = state();
    if (unavailable) return previous;
    const first = items[0]?.id;
    if(view?.selected)return {...(first ? {first} : {}),id:view.selected.id,paged:true};
    if(previous?.paged && items.some(entry=>entry.id===previous.id))return {...(first ? {first} : {}),id:previous.id};
    if (!first) return;
    if (previous && (previous.first === first || previous.first === undefined)
      && items.some(entry => entry.id === previous.id)) {
      return previous.first === first ? previous : { first, id: previous.id };
    }
    return { first, id: first };
  });
  const canRetry = () => state().unavailable && !state().storageDenied && !state().displayError;
  function retryBoard() {
    if (!beforeBoardAction() || !canRetry()) return;
    // A restored collection may have a different head. Match by digest once,
    // then follow new collections to the front as usual.
    setSelection(previous => previous && { id: previous.id });
    request("retry_board");
  }
  // Remember only the reference used for Save as. Files owns the receipt
  // and a retry must start a fresh exchange with a new destination choice.
  const [lastRequest, setLastRequest] = createSignal<string | undefined>(previous => {
    const view=state().view;
    if(view)return view.previous?.id ?? (view.selected?.id===previous ? previous : undefined);
    return state().items.some(entry=>entry.id===previous) ? previous : undefined;
  });
  const position = () => {
    const { items,view } = state();
    if(view)return view.position;
    const selected = selection();
    if (!selected) return 0;
    return Math.max(0, items.findIndex(entry => entry.id === selected.id));
  };
  const item = () => state().view?.selected ?? state().items[position()];
  // A paged reference belongs to one projection. In the legacy list a
  // save-only permission change retires the save button, not the Reader link.
  const [selectedBinding] = createSignal<{ key: string; id: string; cursor?: BoardCursor } | undefined>(previous => {
    const entry = item();
    if (!entry) return;
    const cursor = state().view?.cursor;
    const key = cursor
      ? JSON.stringify([entry.id, cursor.generation, cursor.data, cursor.view])
      : JSON.stringify([entry.id, entry.kind, entry.canRead]);
    if (previous?.key === key) return previous;
    return { key, id: entry.id, ...(cursor ? { cursor } : {}) };
  });
  const articleEdit = () => {
    const { articleEdit: edit, unavailable, storageDenied, view } = state();
    const selected = view?.selected;
    return !unavailable && !storageDenied && selected?.kind === "article" && selected.canRead === true &&
      edit?.id === selected.id && edit.grant ? edit : undefined;
  };
  // The Web host can lose one page refresh without retiring its editor.
  // Only a display failure may keep the hidden owner. Denial drops it.
  const [editOwner] = createSignal<readonly string[] | undefined>(previous => {
    const { view, unavailable, displayError } = state();
    const edit = articleEdit();
    if (edit && view) return [view.cursor.generation, edit.id, edit.grant];
    if (unavailable && displayError) return previous;
  });
  const editKey = () => {
    const owner = editOwner();
    return owner && JSON.stringify(owner);
  };
  // Use the same digest prefix as the exported filename. Extend it only
  // when two different references would still be indistinguishable.
  function referenceTitle(entry: BoardItem | undefined) {
    if (!entry) return "";
    const others = state().items.filter(other => other.title === entry.title && other.id !== entry.id);
    if (!others.length) return entry.title;
    let length = 16;
    while (length < entry.id.length && others.some(other => other.id.startsWith(entry.id.slice(0, length)))) {
      length++;
    }
    return entry.id.slice(0, length) + " · " + entry.title;
  }
  const saveAllowed = (entry: BoardItem | undefined) => entry !== undefined &&
    (entry.canSave === undefined ? state().saveBlocked !== true : entry.canSave);
  const previousRequest = createMemo(() => {
    const view=state().view;
    if(view)return view.previous?.kind !== "excerpt" && view.previous?.canRead && view.previous.canSave ? view.previous : undefined;
    const id = lastRequest();
    if (!id || id === item()?.id || state().unavailable) return;
    return state().items.find(entry => entry.id === id && entry.kind !== "excerpt" && entry.canRead === true && saveAllowed(entry));
  });
  // A host projection can arrive between the rendered click target and the next frame.
  function currentBinding(key: string | undefined) {
    if (!beforeBoardAction()) return;
    const binding = selectedBinding();
    if (!state().unavailable && binding?.key === key) return binding;
  }
  function selectedAction(action: "save_as" | "read_collected" | "remove", key: string) {
    const binding = currentBinding(key);
    const entry = item();
    if (!binding || !entry || entry.id !== binding.id) return;
    if (action === "read_collected" && entry.canRead !== true) return;
    if (action === "save_as") {
      if (!saveAllowed(entry)) return;
      setLastRequest(entry.canRead === true ? entry.id : undefined);
    }
    boundRequest(action, {id: entry.id}, binding.cursor);
  }
  // The fragment owns its text and both navigation buttons. A normal
  // state echo keeps that owner, even when the provider cloned the value.
  const excerptPart = createMemo<BoardState["excerpt"]>(previous => {
    const next = state().excerpt;
    if (!next) return;
    return previous?.id === next.id && previous.offset === next.offset && previous.next === next.next &&
      previous.total === next.total && previous.text === next.text ? previous : next;
  });
  function readExcerpt(key: string, part: "first" | "prev" | "next", shown?: BoardState["excerpt"]) {
    const binding = currentBinding(key);
    const entry = item();
    if (!binding || entry?.id !== binding.id || entry.kind !== "excerpt" || !entry.canRead) return;
    const current = excerptPart();
    let offset = 0;
    if (part === "first") {
      if (current?.id === binding.id) return;
    } else {
      if (!current || current.id !== binding.id || shown !== current) return;
      if (part === "prev") {
        if (current.offset === 0) return;
        if (excerptHistory?.id === binding.id) offset = excerptHistory.previous.get(current.offset) ?? 0;
      } else {
        if (current.next <= current.offset || current.next >= current.total) return;
        if (excerptHistory?.id !== binding.id || current.offset === 0) {
          excerptHistory = {id: binding.id, previous: new Map()};
        }
        offset = current.next;
        excerptHistory.previous.set(offset, current.offset);
      }
    }
    boundRequest("board_read_excerpt", {id: binding.id, offset}, binding.cursor);
  }
  // A disconnected Reader can leave the same references on Board with no
  // readable titles. Unmount the search field, but keep the selected ID.
  const hasTitles = createMemo(() => state().view?.hasReadable ?? state().items.some(entry => entry.canRead !== false));
  const nextReadable = createMemo(() => {
    if (item()?.canRead !== false || state().unavailable) return;
    if(state().view)return state().view?.hasReadable ? item() : undefined;
    const { items } = state();
    const start = position();
    for (let offset = 1; offset < items.length; offset++) {
      const candidate = items[(start + offset) % items.length];
      if (candidate?.canRead === true) return candidate;
    }
  });
  const choose = (entry: BoardItem) => {
    const first = state().items[0];
    if (first) setSelection({ first: first.id, id: entry.id });
  };
  function currentNavigation() {
    const binding = currentBinding(selectedBinding()?.key);
    return total() > 1 ? binding : undefined;
  }
  const move = (delta: number) => {
    const binding = currentNavigation();
    if (!binding) return;
    if (binding.cursor) { windowRequest({kind: "move", delta}, binding.cursor); return; }
    const { items } = state();
    const next = (position() + items.length + delta) % items.length;
    const entry = items[next];
    if (entry) choose(entry);
  };
  function toggleTitles() {
    const binding = currentNavigation();
    if (!binding || !hasTitles()) return;
    if (titles() && binding.cursor) windowRequest({kind: "query", query: ""}, binding.cursor);
    setTitles(!titles());
  }
  function page(delta: number) {
    const binding = currentNavigation();
    if (binding?.cursor && titles() && hasTitles()) windowRequest({kind: "page", delta}, binding.cursor);
  }
  function search(value: string, source: string, revealSelection = false) {
    if (!beforeBoardAction()) return;
    const {view, unavailable} = state();
    if (!view || unavailable || !view.hasReadable || view.total < 2 || !titles() ||
      source !== querySource(view.cursor) || (revealSelection && !query())) return;
    // A code point occupies at most two UTF-16 units. Bound large pastes
    // before expanding them, and send exactly what remains in the field.
    const limited = value.length <= BOARD_QUERY_LIMIT ? value
      : Array.from(value.slice(0, BOARD_QUERY_LIMIT * 2)).slice(0, BOARD_QUERY_LIMIT).join("");
    setQuery(limited);
    windowRequest({kind: "query", query: limited, ...(revealSelection ? {revealSelection: true} : {})}, view.cursor);
  }
  function beforePickTitle() {
    return beforeBoardAction() && !state().unavailable && !state().view && titles() && hasTitles() && total() > 1;
  }
  function pickResult(id: string, key: string | undefined) {
    const binding = currentBinding(key);
    if (titles() && binding?.cursor) windowRequest({kind: "select", id}, binding.cursor);
  }
  // Recreating either group would replace its nodes on an unchanged
  // projection and invalidate the Board snapshot used for focus return.
  const sharedGroups = [
    {kind: "image-item", heading: "Shared images", ids: () => state().boardImages},
    {kind: "history-text", heading: "Shared history", ids: () => state().boardHistory},
  ] as const;
  return (
    <column id="board" gap={12} width="full" minWidth={0} flexShrink={0}>
      <row align="center" justify="between" gap={8} flexWrap={true}>
        <Heading>Staging board</Heading>
        <Show when={!state().unavailable}>
          <label id="board-count" color={theme().muted} fontSize={14}>
            {(state().view ? "Items  ·  " : "Articles  ·  ") + total()}
          </label>
        </Show>
      </row>
      <Show when={state().fileSnapshotError}>
        <label id="board-file-share-error" role="status">{state().fileSnapshotError}</label>
      </Show>
      <Show when={removalStatus()}>
        <label id="board-file-remove-status" role="status">{removalStatus()}</label>
      </Show>
      <Show when={sharedFiles().length > 0}>
        <column id="board-file-shares" gap={8} minWidth={0}>
          <Heading level={2}>Text shared from Files</Heading>
          <Show when={selectedSharedFile()} keyed>{row => (
            <column gap={8} minWidth={0}>
              <Action id="board-file-share-close" quiet onClick={() => {
                if (!beforeBoardAction()) return;
                selectSharedFile(current => current === row ? undefined : current);
              }}>Close shared text</Action>
              <Show when={removalTarget()} keyed>{target => RemovalActions(target)}</Show>
              <label id="board-file-share-text" width="full" selectable>{row.text}</label>
            </column>
          )}</Show>
          <row gap={8} flexWrap={true}>
            <For each={sharedFiles()}>{(row, index) => (
              <Action id={`board-file-share-${row.snapshotId}`} compact onClick={() => {
                if (beforeBoardAction() && sharedFiles().includes(row)) selectSharedFile({ ...row });
              }}>
                {`Open shared text ${index() + 1}`}
              </Action>
            )}</For>
          </row>
        </column>
      </Show>
      <Show when={itemError()}>
        <label id="board-shared-item-error" role="status">{itemError()}</label>
      </Show>
      <For each={sharedGroups}>{group => (
        <Show when={group.ids()?.length}>
          <column id={`board-shared-${group.kind}`} gap={8} minWidth={0}>
            <Heading level={2}>{group.heading}</Heading>
            <row gap={8} flexWrap={true}>
              <For each={group.ids()}>{(id, index) => (
                <Action id={`board-snapshot-${group.kind}-${id}`} compact
                  onClick={() => {
                    if (!beforeBoardAction()) return;
                    if (group.ids()?.includes(id)) request("board_open_snapshot", {kind: group.kind, id});
                  }}>
                  {group.kind === "image-item" ? `Open image ${index() + 1}` : `Open history item ${index() + 1}`}
                </Action>
              )}</For>
            </row>
          </column>
        </Show>
      )}</For>
      <Show when={removalStatus(true)}>
        <label id="board-item-remove-status" role="status">{removalStatus(true)}</label>
      </Show>
      <Show when={openSnapshot()} keyed>{opened => {
        const snapshot = opened.value;
        return <column gap={8} minWidth={0}>
          <Action id="board-close-snapshot" quiet onClick={() => {
            if (!beforeBoardAction()) return;
            if (openSnapshot() === opened) request("board_close_snapshot");
          }}>Close shared item</Action>
          <Show when={itemRemovalTarget()} keyed>{target => RemovalActions(target)}</Show>
          {snapshot.kind === "image-item" ? (
            <image id="board-shared-image" src={snapshot.preview} alt="Shared image" width="full" height={240} fit="contain" />
          ) : (
            <>
              <label id="board-shared-history-text" width="full" selectable>{snapshot.text}</label>
              <label id="board-shared-history-details" width="full" selectable>
                {`${snapshot.source.ownerId} · ${snapshot.source.state} · ${new Date(snapshot.source.capturedAt).toLocaleString()}`}
              </label>
            </>
          )}
        </column>;
      }}</Show>
      <Show when={!state().unavailable} fallback={
        <column gap={10} minWidth={0} background={theme().group} padding={16} radius={12}>
          <label id="board-unavailable" color={theme().bad}>
            {state().displayError || (state().storageDenied
              ? "Board storage access is unavailable. Saved articles have not been removed."
              : "Cannot read this collection. Check your saved data and file access, then retry.")}
          </label>
          <Show when={canRetry()}>
            <row>
              <Action id="board-retry" onClick={retryBoard}>Retry</Action>
            </row>
          </Show>
        </column>
      }>
        <Show when={item()} fallback={
          <column id="board-empty" minWidth={0} padding={18} radius={12} gap={8} background={theme().group}>
            <Heading level={2}>Keep articles for later</Heading>
            <label color={theme().muted}>Use Add to board in Reader. You can save a copy to Documents or Archive here.</label>
          </column>
        }>
          <row width="full" minWidth={0} gap={12} align="start" flexWrap={true}>
            <Show when={total() > 1}>
              <column width={260} flexGrow={1} flexShrink={1} minWidth={236} radius={12}
                padding={8} gap={10} background={theme().group}>
                <row flexWrap={true} gap={6} align="center" justify="between">
                  <Action id="board-prev" compact onClick={() => move(-1)}>Previous</Action>
                  <label id="board-position" color={theme().muted} fontSize={13}>
                    {position() + 1 + " / " + total()}
                  </label>
                  <Action id="board-next" compact onClick={() => move(1)}>Next</Action>
                  <Show when={hasTitles()}>
                    <Action id="board-titles" compact quiet onClick={toggleTitles}>
                      {titles() ? "Close" : "Titles"}
                    </Action>
                  </Show>
                </row>
                <Show when={titles() && hasTitles()}>
                  <Show when={state().view} fallback={
                    <WorkList id="board" items={state().items} selected={item()}
                      itemKey={entry => entry.id} title={referenceTitle} placeholder="Search collected titles"
                      beforePick={beforePickTitle} onPick={choose} />
                  }>
                    <Show when={querySource(state().view?.cursor)} keyed>{source => (
                      <>
                        <Input id="board-search" name="Search collected titles" theme={theme().name}
                          placeholder="Search collected titles" value={query()}
                          onInput={value => search(value, source)} />
                        <Show when={query().length > 0}>
                          <Action id="board-search-clear" compact quiet onClick={() => search("", source, true)}>Clear search</Action>
                        </Show>
                      </>
                    )}</Show>
                    <label id="board-list-count" role="status" color={theme().muted}>
                      {"Matches · " + (state().view?.matched ?? 0)}
                    </label>
                    <row gap={6}>
                      <Action id="board-list-prev" compact disabled={(state().view?.offset ?? 0)===0} onClick={() => page(-1)}>Previous results</Action>
                      <Action id="board-list-next" compact disabled={(state().view?.offset ?? 0)+4>=(state().view?.matched ?? 0)} onClick={() => page(1)}>Next results</Action>
                    </row>
                    {/* Preserve focus on an unchanged page. A new cursor retires every old row. */}
                    <Show when={selectedBinding()?.key} keyed>{key => (
                      <For each={state().items} keyed={entry => entry.id}>{entry => (
                        <Show when={entry().id === item()?.id} fallback={
                          <Action id={"board-pick-" + entry().id} fullWidth quiet onClick={() => pickResult(entry().id, key)}>{rowTitle(entry())}</Action>
                        }><label id="board-selected" color={theme().ink}>{rowTitle(entry())}</label></Show>
                      )}</For>
                    )}</Show>
                  </Show>
                </Show>
              </column>
            </Show>
            <Show when={selectedBinding()} keyed>{({key}) => (
            <column width={368} flexGrow={3} flexShrink={1} minWidth={236} gap={12} padding={2}>
              <label id="board-title" selectable={item()?.canRead === true}
                width="full" color={theme().ink} fontWeight="bold" fontSize={24}>
                {referenceTitle(item())}
              </label>
              {/* Retire all action nodes when the selected reference changes. */}
              <Show when={item()?.id} keyed>
                {id => (
                  <row flexWrap={true} gap={8} align="center" justify="between">
                    {/* Each connection retires its own button without resetting the selected reference. */}
                    <Show when={item()?.kind !== "excerpt"}>
                    <Show when={item()?.canRead === true ? "ready" : "blocked"} keyed>
                      {access => (
                        <Action id="board-read" disabled={access === "blocked"}
                          onClick={() => selectedAction("read_collected", key)}>Open in Reader</Action>
                      )}
                    </Show>
                    </Show>
                    <Show when={!saveAllowed(item()) ? "blocked" : "ready"} keyed>
                      {access => (
                        <row restoreFocus={true}>
                          <Action id="save-as" primary disabled={access === "blocked"} onClick={() => selectedAction("save_as", key)}>Save as…</Action>
                        </row>
                      )}
                    </Show>
                    <Action id="board-remove" danger onClick={() => selectedAction("remove", key)}>Remove from board</Action>
                  </row>
                )}
              </Show>
              <Show when={item()?.kind === "excerpt" && item()?.canRead === true}>
                <label id="board-excerpt-source" color={theme().muted}>{item()?.chapter + " · passage " + item()?.passage + (item()?.metadataTruncated ? " · source label shortened" : "")}</label>
                <Show when={excerptPart()?.id === item()?.id} fallback={
                  <Action id="board-excerpt-read" onClick={() => readExcerpt(key, "first")}>Read excerpt</Action>
                }>
                  <Show when={excerptPart()} keyed>{fragment => (
                    <label id="board-excerpt-text" width="full" color={theme().ink} selectable>{fragment.text}</label>
                  )}</Show>
                  <Show when={(excerptPart()?.offset ?? 0) > 0 || (excerptPart()?.next ?? 0) < (excerptPart()?.total ?? 0)}>
                    <label id="board-excerpt-range" color={theme().muted}>Showing part of the saved excerpt. Continue to read the complete text.</label>
                  </Show>
                  {/* Keep the row mounted so each retired button is removed from the host. */}
                  <row gap={8} flexWrap={true}>
                    <Show when={(excerptPart()?.offset ?? 0) > 0 && excerptPart()} keyed>{fragment => (
                      <Action id="board-excerpt-prev" onClick={() => readExcerpt(key, "prev", fragment)}>Previous part</Action>
                    )}</Show>
                    <Show when={(excerptPart()?.next ?? 0) < (excerptPart()?.total ?? 0) && excerptPart()} keyed>{fragment => (
                      <Action id="board-excerpt-next" onClick={() => readExcerpt(key, "next", fragment)}>Next part</Action>
                    )}</Show>
                  </row>
                </Show>
                <Show when={item()?.canSave === false}><label color={theme().muted}>Saving this source is unavailable.</label></Show>
              </Show>
              <Show when={item()?.canRead !== true}>
                <label id="read-unavailable" width="full" color={theme().muted}>
                  {item()?.kind === "excerpt"
                    ? "This excerpt or Books access is unavailable. Review Books access in Apps."
                    : item()?.canRead === false && !state().saveBlocked
                      ? "Reopen the original feed in Reader to read or save this article again."
                      : "This item cannot be opened in Reader."}
                </label>
                <Show when={nextReadable()}>
                  <row flexWrap={true}>
                    <Action id="board-next-readable" compact onClick={() => {
                      const binding = currentBinding(key);
                      const next = nextReadable();
                      if (!binding || !next) return;
                      if (binding.cursor) windowRequest({kind: "move_readable", delta: 1}, binding.cursor);
                      else choose(next);
                    }}>Next readable article</Action>
                  </row>
                </Show>
              </Show>
              <Show when={!saveAllowed(item())}>
                <label id="save-blocked" width="full" color={theme().warn}>{item()?.kind === "excerpt"
                  ? "Saving requires both connections. Review Books to Board and Board to Files in Apps."
                  : "Saving requires both connections. Review Reader to Board and Board to Files in Apps."}</label>
              </Show>
              <panel height={1} width="full" background={theme().line} />
              <Show when={previousRequest()?.id} keyed>
                {requestedId => (
                  <row flexWrap={true}>
                    <Action id="board-last-request" compact onClick={() => {
                      const binding = currentBinding(key);
                      const entry = previousRequest();
                      if (!binding || entry?.id !== requestedId) return;
                      if (binding.cursor) windowRequest({kind: "return_previous", id: requestedId}, binding.cursor);
                      else choose(entry);
                    }}>Return to last save request</Action>
                  </row>
                )}
              </Show>
              <label width="full" color={theme().muted}>Save a text copy to Documents or Archive. The original feed stays unchanged.</label>
              <label color={theme().muted} fontSize={13}>Removing a reference keeps all saved copies.</label>
            </column>
            )}</Show>
          </row>
        </Show>
      </Show>
      <Show when={editKey()} keyed>
        {key => <BoardArticleEditor
          projection={() => editKey() === key ? articleEdit() : undefined}
          send={(action, data) => {
            const cursor = state().view?.cursor;
            if (writePending() || !cursor || editKey() !== key) return false;
            boundRequest(action, data, cursor);
            return true;
          }} />}
      </Show>
    </column>
  );
}, {board_document:value => {
  // Invalid durable input rejects this operation without stopping the Board app.
  try {return documents.receive(value);} catch (error) {
    if (error instanceof SyntaxError) return null;
    if (error instanceof Error && (
      error.message === "Invalid legacy collection" || error.message === "Invalid excerpt snapshot" ||
      /^(Invalid collection|Unknown or unreadable collection format|Unknown collection|Collection exceeds|Collection entry changed|Collection transaction expired or changed|A collected snapshot changed identity)/.test(error.message)
    )) return null;
    throw error;
  }
}, board_list_protocol: () => ({version:1}),
  board_file_text_protocol: () => ({version:1, openShared:true, document:true, remove:true}),
  board_file_text: boardFileText,
  board_item_protocol: () => ({version:1, remove:true}),
  board_image_index: boardImageIndex,
});
