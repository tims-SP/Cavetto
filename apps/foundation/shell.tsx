// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { start, Action } from "./app.tsx";
import { Animated } from "../../packages/ui-kit/solid/motion.jsx";
import { Show } from "solid-js";

interface DestinationProps {
  name: string;
  selected: string;
  request: (action: string, data?: Record<string, unknown>) => void;
  children?: unknown;
}

function Destination(props: DestinationProps) {
  const active = () => props.selected === props.name;
  return (
    <column align="center" gap={4}>
      <Action id={`nav-${props.name}`} primary={active()} onClick={() => props.request(props.name)}>
        {props.children}
      </Action>
      <Animated id={`indicator-${props.name}`} prop="width" width={0} height={3}
        radius={2} background="#278476" value={active() ? 34 : 0} duration={180} easing="ease_out" />
    </column>
  );
}

interface ShellState {
  rail: boolean;
  skin: string;
  selected: string;
  status?: string;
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
      <panel id="shell-nav" flexShrink={0} direction={state().rail ? "column" : "row"} gap={6}>
        <Destination name="reader" selected={state().selected} request={request}>Reader</Destination>
        <Destination name="board" selected={state().selected} request={request}>Board</Destination>
        <Destination name="files" selected={state().selected} request={request}>Files</Destination>
        <Destination name="home" selected={state().selected} request={request}>Home</Destination>
        <Destination name="images" selected={state().selected} request={request}>Images</Destination>
        <Destination name="books" selected={state().selected} request={request}>Books</Destination>
        <Destination name="video" selected={state().selected} request={request}>Video</Destination>
      </panel>
      <row flex={1} minWidth={0} minHeight={0} gap={10}>
        <column id="app-surface" minWidth={0} flex={1} padding={state().rail ? 10 : 14} gap={10} overflow="scroll" minHeight={0} background="#FFFFFF" radius={12} />
        <Show when={state().skin === "deck"}>
          <column id="aux-surface" minWidth={0} flex={1} padding={state().rail ? 10 : 14} gap={10} overflow="scroll" minHeight={0} background="#F8FBFA" radius={12} />
        </Show>
      </row>
    </panel>
    <label id="shell-status" fontSize={13} color="#30564F">{state().status || "Ready"}</label>
  </column>
));
