import { start, Action, DestinationAction, type DestinationProps, type ShellNavigation } from "./app.tsx";
import { Animated } from "../../packages/ui-kit/solid/motion.jsx";

function DeckDestination(props: DestinationProps) {
  const active = () => props.state.selected === props.name;
  return (
    <row align="center" gap={6}>
      <DestinationAction name={props.name} label={props.label} state={props.state} request={props.request} />
      <Animated id={`deck-indicator-${props.name}`} prop="width" width={0} height={4}
        radius={2} background="#1B6B5F" value={active() ? 18 : 0} duration={160} easing="ease_out" />
    </row>
  );
}

start<ShellNavigation>({ selected: "reader", status: "Deck workspace ready" }, (state, request) => (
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
        <row id="shell-nav" flex={1} minWidth={0} flexWrap={true} gap={6}>
          <DeckDestination name="reader" label="Reader" state={state()} request={request} />
          <DeckDestination name="board" label="Board" state={state()} request={request} />
          <DeckDestination name="files" label="Files" state={state()} request={request} />
          <DeckDestination name="home" label="Home" state={state()} request={request} />
          <DeckDestination name="images" label="Images" state={state()} request={request} />
          <DeckDestination name="books" label="Books" state={state()} request={request} />
          <DeckDestination name="video" label="Video" state={state()} request={request} />
        </row>
        <label id="shell-status" fontSize={13} color="#1F473F">{state().status || "Ready"}</label>
      </row>
    </column>
  </column>
));
