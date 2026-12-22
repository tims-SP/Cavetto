// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import { start, Heading, Action, theme } from "./app.tsx";
import { WorkList } from "./work-list.tsx";
import { BoardDocumentTransport } from "./board-document-transport.ts";
import { Show, createMemo, createSignal } from "solid-js";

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

interface BoardState {
  items: BoardItem[];
  saveBlocked?: boolean;
  unavailable?: boolean;
  storageDenied?: boolean;
  displayError?: string;
  excerpt?: {id:string; offset:number; next:number; total:number; text:string};
}

const documents = new BoardDocumentTransport();

start<BoardState>({ items: [] }, (state, request) => {
  const [titles, setTitles] = createSignal(false);
  const [excerptHistory, setExcerptHistory] = createSignal<{id:string; offsets:number[]}>();
  const [selection, setSelection] = createSignal<{ first?: string; id: string } | undefined>(previous => {
    const { items, unavailable } = state();
    if (unavailable) return previous;
    const first = items[0]?.id;
    if (!first) return;
    if (previous && (previous.first === first || previous.first === undefined)
      && items.some(entry => entry.id === previous.id)) {
      return previous.first === first ? previous : { first, id: previous.id };
    }
    return { first, id: first };
  });
  function retryBoard() {
    if (!state().unavailable || state().storageDenied) return;
    // A restored collection may have a different head. Match by digest once,
    // then follow new collections to the front as usual.
    setSelection(previous => previous && { id: previous.id });
    request("retry_board");
  }
  // Remember only the reference used for Save as. Files owns the receipt
  // and a retry must start a fresh exchange with a new destination choice.
  const [lastRequest, setLastRequest] = createSignal<string | undefined>(previous =>
    state().items.some(entry => entry.id === previous) ? previous : undefined);
  const position = () => {
    const { items } = state();
    const selected = selection();
    if (!selected) return 0;
    return Math.max(0, items.findIndex(entry => entry.id === selected.id));
  };
  const item = () => state().items[position()];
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
    const id = lastRequest();
    if (!id || id === item()?.id || state().unavailable) return;
    return state().items.find(entry => entry.id === id && entry.canRead === true && saveAllowed(entry));
  });
  function saveAs() {
    const entry = item();
    if (!entry || state().unavailable || !saveAllowed(entry)) return;
    setLastRequest(entry.canRead === true ? entry.id : undefined);
    request("save_as", { id: entry.id });
  }
  // A disconnected Reader can leave the same references on Board with no
  // readable titles. Unmount the search field, but keep the selected ID.
  const hasTitles = createMemo(() => state().items.some(entry => entry.canRead !== false));
  const nextReadable = createMemo(() => {
    if (item()?.canRead !== false || state().unavailable) return;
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
  const move = (delta: number) => {
    const { items } = state();
    if (items.length < 2) return;
    const next = (position() + items.length + delta) % items.length;
    const entry = items[next];
    if (entry) choose(entry);
  };
  const readCollected = (entry: BoardItem) => {
    if (entry.canRead !== true || state().unavailable === true) return;
    request("read_collected", { id: entry.id });
  };
  return (
    <column id="board" gap={12} width="full" minWidth={0} flexShrink={0}>
      <row align="center" justify="between" gap={8} flexWrap={true}>
        <Heading>Staging board</Heading>
        <Show when={!state().unavailable}>
          <label id="board-count" color={theme().muted} fontSize={14}>
            {"Articles  ·  " + state().items.length}
          </label>
        </Show>
      </row>
      <Show when={!state().unavailable} fallback={
        <column gap={10} minWidth={0} background={theme().group} padding={16} radius={12}>
          <label id="board-unavailable" color={theme().bad}>
            {state().displayError || (state().storageDenied
              ? "Board storage access is unavailable. Saved articles have not been removed."
              : "Cannot read this collection. Check your saved data and file access, then retry.")}
          </label>
          <Show when={!state().storageDenied && !state().displayError}>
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
            <Show when={state().items.length > 1}>
              <column width={260} flexGrow={1} flexShrink={1} minWidth={236} radius={12}
                padding={8} gap={10} background={theme().group}>
                <row flexWrap={true} gap={6} align="center" justify="between">
                  <Action id="board-prev" compact onClick={() => move(-1)}>Previous</Action>
                  <label id="board-position" color={theme().muted} fontSize={13}>
                    {position() + 1 + " / " + state().items.length}
                  </label>
                  <Action id="board-next" compact onClick={() => move(1)}>Next</Action>
                  <Show when={hasTitles()}>
                    <Action id="board-titles" compact quiet onClick={() => setTitles(!titles())}>
                      {titles() ? "Close" : "Titles"}
                    </Action>
                  </Show>
                </row>
                <Show when={titles() && hasTitles()}>
                  <WorkList id="board" items={state().items} selected={item()}
                    title={referenceTitle} placeholder="Search collected titles" onPick={choose} />
                </Show>
              </column>
            </Show>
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
                          onClick={() => { const entry = item(); if (entry) readCollected(entry); }}>Open in Reader</Action>
                      )}
                    </Show>
                    </Show>
                    <Show when={!saveAllowed(item()) ? "blocked" : "ready"} keyed>
                      {access => (
                        <Action id="save-as" primary disabled={access === "blocked"} onClick={saveAs}>Save as…</Action>
                      )}
                    </Show>
                    <Action id="board-remove" danger onClick={() => request("remove", { id })}>Remove from board</Action>
                  </row>
                )}
              </Show>
              <Show when={item()?.kind === "excerpt" && item()?.canRead === true}>
                <label id="board-excerpt-source" color={theme().muted}>{item()?.chapter + " · passage " + item()?.passage + (item()?.metadataTruncated ? " · source label shortened" : "")}</label>
                <Show when={state().excerpt?.id === item()?.id} fallback={
                  <Action id="board-excerpt-read" onClick={() => {const entry = item(); if (entry) {setExcerptHistory({id:entry.id,offsets:[]}); request("board_read_excerpt", {id:entry.id,offset:0});}}}>Read excerpt</Action>
                }>
                  <label id="board-excerpt-text" width="full" color={theme().ink}>{state().excerpt?.text}</label>
                  <Show when={(state().excerpt?.offset ?? 0) > 0 || (state().excerpt?.next ?? 0) < (state().excerpt?.total ?? 0)}>
                    <label id="board-excerpt-range" color={theme().muted}>Showing part of the saved excerpt. Continue to read the complete text.</label>
                  </Show>
                  <row gap={8} flexWrap={true}>
                    <Show when={(excerptHistory()?.id === item()?.id ? excerptHistory()?.offsets.length : 0) || (state().excerpt?.offset ?? 0) > 0}>
                      <Action id="board-excerpt-prev" onClick={() => {const view = state().excerpt; if (!view || view.id !== item()?.id) return;
                        const prior = excerptHistory()?.id === view.id ? excerptHistory()?.offsets ?? [] : [];
                        const offset = prior[prior.length - 1] ?? 0; setExcerptHistory({id:view.id,offsets:prior.slice(0,-1)}); request("board_read_excerpt", {id:view.id,offset});}}>Previous part</Action>
                    </Show>
                    <Show when={(state().excerpt?.next ?? 0) < (state().excerpt?.total ?? 0)}>
                      <Action id="board-excerpt-next" onClick={() => {const view = state().excerpt; if (!view || view.id !== item()?.id) return;
                        const prior = excerptHistory()?.id === view.id ? excerptHistory()?.offsets ?? [] : [];
                        setExcerptHistory({id:view.id,offsets:[...prior,view.offset]}); request("board_read_excerpt", {id:view.id,offset:view.next});}}>Next part</Action>
                    </Show>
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
                      const next = nextReadable();
                      if (next) choose(next);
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
              <Show when={previousRequest()}>
                <row flexWrap={true}>
                  <Action id="board-last-request" compact onClick={() => {
                    const entry = previousRequest();
                    if (entry) choose(entry);
                  }}>Return to last save request</Action>
                </row>
              </Show>
              <label width="full" color={theme().muted}>Save a text copy to Documents or Archive. The original feed stays unchanged.</label>
              <label color={theme().muted} fontSize={13}>Removing a reference keeps all saved copies.</label>
            </column>
          </row>
        </Show>
      </Show>
    </column>
  );
}, {board_document:value => documents.receive(value)});
