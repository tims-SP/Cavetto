// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import { start, Heading, Action, theme } from "./app.tsx";
import { WorkList } from "./work-list.tsx";
import { Show, createSignal } from "solid-js";

interface BoardItem {
  id: string;
  title: string;
  canRead?: boolean;
}

interface BoardState {
  items: BoardItem[];
  saveBlocked?: boolean;
  unavailable?: boolean;
  storageDenied?: boolean;
}

start<BoardState>({ items: [] }, (state, request) => {
  const [titles, setTitles] = createSignal(false);
  const [selection, setSelection] = createSignal<{ first: string; id: string }>();
  const position = () => {
    const { items } = state();
    const selected = selection();
    if (!selected || items[0]?.id !== selected.first) return 0;
    return Math.max(0, items.findIndex(entry => entry.id === selected.id));
  };
  const item = () => state().items[position()];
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
            {state().storageDenied
              ? "Board storage access is unavailable. Saved articles have not been removed."
              : "Cannot read this collection. Check your saved data and file access, then retry."}
          </label>
          <Show when={!state().storageDenied}>
            <row>
              <Action id="board-retry" onClick={() => request("retry_board")}>Retry</Action>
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
                  <Action id="board-titles" compact quiet onClick={() => setTitles(!titles())}>
                    {titles() ? "Close" : "Titles"}
                  </Action>
                </row>
                <Show when={titles()}>
                  <WorkList id="board" items={state().items} selected={item()}
                    title={(entry: BoardItem) => entry.title} placeholder="Search collected titles" onPick={choose} />
                </Show>
              </column>
            </Show>
            <column width={368} flexGrow={3} flexShrink={1} minWidth={236} gap={12} padding={2}>
              <label id="board-title" width="full" color={theme().ink} fontWeight="bold" fontSize={24}>
                {item()?.title}
              </label>
              <row flexWrap={true} gap={8} align="center" justify="between">
                <Action id="board-read" disabled={item()?.canRead !== true}
                  onClick={() => { const entry = item(); if (entry) readCollected(entry); }}>Open in Reader</Action>
                <Action id="save-as" primary disabled={state().saveBlocked === true}
                  onClick={() => request("save_as", { id: item()?.id })}>Save as…</Action>
                <Action id="board-remove" danger onClick={() => request("remove", { id: item()?.id })}>Remove from board</Action>
              </row>
              <Show when={item()?.canRead !== true}>
                <label id="read-unavailable" width="full" color={theme().muted}>This item cannot be opened in Reader.</label>
              </Show>
              <Show when={state().saveBlocked === true}>
                <label id="save-blocked" width="full" color={theme().warn}>Saving requires both connections. Review Reader to Board and Board to Files in Apps.</label>
              </Show>
              <panel height={1} width="full" background={theme().line} />
              <label width="full" color={theme().muted}>Save a text copy to Documents or Archive. The original feed stays unchanged.</label>
              <label color={theme().muted} fontSize={13}>Removing a reference keeps all saved copies.</label>
            </column>
          </row>
        </Show>
      </Show>
    </column>
  );
});
