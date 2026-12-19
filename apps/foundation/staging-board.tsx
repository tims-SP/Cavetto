// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { start, Heading, Action } from "./app.tsx";
import { Show, createSignal } from "solid-js";

interface BoardItem {
  id: string;
  title: string;
}

interface BoardState {
  items: BoardItem[];
}

start<BoardState>({ items: [] }, (state, request) => {
  const [pos, setPos] = createSignal(0);
  const item = () => state().items[pos() % state().items.length];
  return (
    <column id="board" gap={14}>
      <Heading>Staging board</Heading>
      <label id="board-count" color="#46655F">{`Collected articles  ·  ${state().items.length}`}</label>
      <Show when={item()} fallback={<label color="#536B66">Add an article in Reader to get started.</label>}>
        <label id="board-title" color="#163F36" fontSize={18}>{item()?.title}</label>
        <row flexWrap={true} gap={8}>
          <Action id="board-next" onClick={() => setPos(pos()+1)}>Next</Action>
          <Action id="board-remove" onClick={() => request("remove", { id: item()?.id })}>Remove</Action>
          <Action id="save-as" primary onClick={() => request("save_as", { id: item()?.id })}>Save as…</Action>
        </row>
      </Show>
    </column>
  );
});
