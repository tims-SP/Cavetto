// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import { start, Heading, Action } from "./app.tsx";
import { Show, createSignal } from "solid-js";

interface BoardItem {
  id: string;
  title: string;
}

interface BoardState {
  items: BoardItem[];
  unavailable?: boolean;
}

start<BoardState>({ items: [] }, (state, request) => {
  const [selection, setSelection] = createSignal<{ first: string; id: string }>();
  const position = () => {
    const { items } = state();
    const selected = selection();
    if (!selected || items[0]?.id !== selected.first) return 0;
    return Math.max(0, items.findIndex(entry => entry.id === selected.id));
  };
  const item = () => state().items[position()];
  const move = (delta: number) => {
    const { items } = state();
    if (items.length < 2) return;
    const next = (position() + items.length + delta) % items.length;
    const first = items[0];
    const entry = items[next];
    if (first && entry) setSelection({ first: first.id, id: entry.id });
  };
  return (
    <column id="board" gap={14} minWidth={0}>
      <Heading>Staging board</Heading>
      <Show when={!state().unavailable} fallback={
        <column gap={8}>
          <label id="board-unavailable" color="#843C20">Cannot read this collection. Check your saved data and file access, then retry.</label>
          <Action id="board-retry" onClick={() => request("retry_board")}>Retry</Action>
        </column>
      }>
        <label id="board-count" color="#46655F">{`Collected articles  ·  ${state().items.length}`}</label>
        <Show when={item()} fallback={<label color="#536B66">Add an article in Reader to get started.</label>}>
          <label id="board-title" color="#163F36" fontSize={18}>{item()?.title}</label>
          <Show when={state().items.length > 1}>
            <row flexWrap={true} gap={8} align="center">
              <Action id="board-prev" onClick={() => move(-1)}>Previous</Action>
              <label id="board-position" color="#46655F">{`${position() + 1} / ${state().items.length}`}</label>
              <Action id="board-next" onClick={() => move(1)}>Next</Action>
            </row>
          </Show>
          <row flexWrap={true} gap={8}>
            <Action id="board-remove" onClick={() => request("remove", { id: item()?.id })}>Remove</Action>
            <Action id="save-as" primary onClick={() => request("save_as", { id: item()?.id })}>Save as…</Action>
          </row>
        </Show>
      </Show>
    </column>
  );
});
