import { start, Action, DestinationAction, type DestinationProps, type ShellNavigation } from "./app.tsx";
import { Animated } from "../../packages/ui-kit/solid/motion.jsx";
import { Show } from "solid-js";

function Destination(props: DestinationProps) {
  const active = () => props.state.selected === props.name;
  return (
    <column align="center" gap={4}>
      <DestinationAction name={props.name} label={props.label} state={props.state} request={props.request} />
      <Animated id={`indicator-${props.name}`} prop="width" width={0} height={3}
        radius={2} background="#278476" value={active() ? 34 : 0} duration={180} easing="ease_out" />
    </column>
  );
}

interface ShellState extends ShellNavigation {
  rail: boolean;
  skin: string;
}

start<ShellState>({ rail: false, skin: "columns", selected: "reader" }, (state, request) => (
  <column id="cavetto-shell" background="#F3F6F4" width="full" height="full" padding={12} gap={12}>
    <row align="center" justify="between" gap={12}>
      <label fontSize={23} color="#145E52" fontWeight="bold">Cavetto</label>
      <row align="center" gap={8}>
        <Action id="skin-switch" onClick={() => request("switch_skin")}>
          {state().rail ? "Top tabs" : "Sidebar"}
        </Action>
        <Action id="skin-deck" onClick={() => request("switch_skin", { skin: state().skin === "deck" ? "columns" : "deck" })}>
          {state().skin === "deck" ? "Single pane" : "Split deck"}
        </Action>
      </row>
    </row>
    <panel id="shell-layout" direction={state().rail ? "row" : "column"} gap={10} flexShrink={1} minHeight={0}>
      <panel id="shell-nav" flexShrink={0} flexWrap={!state().rail} direction={state().rail ? "column" : "row"} gap={6}>
        <Destination name="reader" label="Reader" state={state()} request={request} />
        <Destination name="board" label="Board" state={state()} request={request} />
        <Destination name="files" label="Files" state={state()} request={request} />
        <Destination name="home" label="Home" state={state()} request={request} />
        <Destination name="images" label="Images" state={state()} request={request} />
        <Destination name="books" label="Books" state={state()} request={request} />
        <Destination name="video" label="Video" state={state()} request={request} />
      </panel>
      <row flex={1} minWidth={0} minHeight={0} gap={10} align="stretch"
        flexWrap={state().skin === "deck"} overflow={state().skin === "deck" ? "scroll" : undefined}>
        <column id="app-surface" width={state().skin === "deck" ? 260 : undefined} minWidth={0} flex={1} padding={state().rail ? 10 : 14} gap={10} overflow="scroll" minHeight={0} background="#FFFFFF" radius={12} />
        <Show when={state().skin === "deck"}>
          <column id="aux-surface" width={260} minWidth={0} flex={1} padding={state().rail ? 10 : 14} gap={10} overflow="scroll" minHeight={0} background="#F8FBFA" radius={12} />
        </Show>
      </row>
    </panel>
    <label id="shell-status" fontSize={13} color="#30564F">{state().status || "Ready"}</label>
  </column>
));
