// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { start, Action } from "./app.tsx";
import { Animated } from "../../packages/ui-kit/solid/motion.jsx";

interface DeckDestinationProps {
  name: string;
  selected: string;
  request: (action: string, data?: Record<string, unknown>) => void;
  children?: unknown;
}

function DeckDestination(props: DeckDestinationProps) {
  const active = () => props.selected === props.name;
  return (
    <row align="center" gap={6}>
      <Action id={`nav-${props.name}`} primary={active()} onClick={() => props.request(props.name)}>
        {props.children}
      </Action>
      <Animated id={`deck-indicator-${props.name}`} prop="width" width={0} height={4}
        radius={2} background="#1B6B5F" value={active() ? 18 : 0} duration={160} easing="ease_out" />
    </row>
  );
}

interface DeckState {
  selected: string;
  status?: string;
}

start<DeckState>({ selected: "reader", status: "Deck workspace ready" }, (state, request) => (
  <column id="cavetto-shell" background="#EDF3F0" width="full" height="full" padding={10} gap={8}>
    <column id="shell-deck" flex={1} minHeight={0} gap={8}>
      <row align="center" justify="between" gap={10}>
        <row align="center" gap={8}>
          <label fontSize={20} color="#10493F" fontWeight="bold">Cavetto Deck</label>
          <label id="skin-badge" fontSize={12} color="#346158">Dual Surface</label>
        </row>
        <row align="center" gap={8}>
          <Action id="skin-switch" onClick={() => request("switch_skin", { skin: "columns" })}>
            Standard Shell
          </Action>
        </row>
      </row>
      <row id="shell-workspace" flex={1} minHeight={0} gap={10}>
        <column id="app-surface" flex={1} minWidth={0} minHeight={0} overflow="scroll"
          padding={12} gap={10} background="#FFFFFF" radius={10} />
        <column id="aux-surface" flex={1} minWidth={0} minHeight={0} overflow="scroll"
          padding={12} gap={10} background="#F8FBFA" radius={10} />
      </row>
      <row id="shell-dock" align="center" justify="between" gap={8} padding={6} background="#DFEAE4" radius={8}>
        <row id="shell-nav" gap={6}>
          <DeckDestination name="reader" selected={state().selected} request={request}>Reader</DeckDestination>
          <DeckDestination name="board" selected={state().selected} request={request}>Board</DeckDestination>
          <DeckDestination name="files" selected={state().selected} request={request}>Files</DeckDestination>
          <DeckDestination name="home" selected={state().selected} request={request}>Home</DeckDestination>
          <DeckDestination name="images" selected={state().selected} request={request}>Images</DeckDestination>
          <DeckDestination name="books" selected={state().selected} request={request}>Books</DeckDestination>
          <DeckDestination name="video" selected={state().selected} request={request}>Video</DeckDestination>
        </row>
        <label id="shell-status" fontSize={13} color="#1F473F">{state().status || "Ready"}</label>
      </row>
    </column>
  </column>
));
