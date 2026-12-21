// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { start, Heading, Action } from "./app.tsx";
import { Show, createSignal } from "solid-js";

interface Placement {
  id: number;
  provider: string;
  contract: number;
  size: string;
  hidden: boolean;
}

interface HomeState {
  placements: Placement[];
  next_id: number;
  status?: string;
  notice?: string;
  providers?: string[];
}

start<HomeState>({ placements: [], next_id: 1, status: "", notice: "" }, (state, request) => {
  const [pos, setPos] = createSignal(0);
  const count = () => state().placements.length;
  const item = () => count() ? state().placements[pos() % count()] : undefined;
  const move = (delta: number) => count() && setPos((pos() + delta + count()) % count());
  return (
    <column id="home" gap={10} minWidth={0}>
      <Heading>Home</Heading>
      <label id="home-count" color="#46655F">{`Placements · ${count()}`}</label>
      <row flexWrap={true} gap={8}>
        <Action id="home-add-news" onClick={() => request("home_add", { provider: "news" })}>Add news</Action>
        <Action id="home-add-files" onClick={() => request("home_add", { provider: "files" })}>Add files</Action>
        <Action id="home-reset" onClick={() => request("home_reset")}>Reset layout</Action>
      </row>
      <Show when={item()} fallback={<label color="#536B66">No placements yet.</label>}>
        <label id="home-placement" color="#163F36" fontSize={18}>
          {`${item()?.provider} · ${item()?.size}${item()?.hidden ? " · hidden" : ""}`}
        </label>
        <row flexWrap={true} gap={8}>
          <Action id="home-prev" onClick={() => move(-1)}>Previous</Action>
          <Action id="home-next" onClick={() => move(1)}>Next</Action>
          <Action id="home-earlier" onClick={() => request("home_edit", { edit: "earlier", id: item()?.id })}>Earlier</Action>
          <Action id="home-later" onClick={() => request("home_edit", { edit: "later", id: item()?.id })}>Later</Action>
          <Action id="home-resize" onClick={() => request("home_edit", { edit: "resize", id: item()?.id })}>Resize</Action>
          <Action id="home-hide" onClick={() => request("home_edit", { edit: "hide", id: item()?.id })}>
            {item()?.hidden ? "Show" : "Hide"}
          </Action>
          <Action id="home-duplicate" onClick={() => request("home_edit", { edit: "duplicate", id: item()?.id })}>Duplicate</Action>
          <Action id="home-remove" onClick={() => request("home_edit", { edit: "remove", id: item()?.id })}>Remove</Action>
        </row>
      </Show>
      <Show when={state().notice}>
        <label id="home-notice" color="#8A5A18">{state().notice}</label>
      </Show>
      <label id="home-status" color="#30564F">{state().status || "Ready"}</label>
    </column>
  );
});
