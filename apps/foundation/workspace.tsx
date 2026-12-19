// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { For, Show } from "solid-js";
import { Animated } from "../../packages/ui-kit/solid/motion.jsx";
import { Action, applications, DestinationAction, interaction, start, theme } from "./app.tsx";
import { WorkspaceFind } from "./workspace-find.tsx";
import { WorkspaceSection } from "./workspace-sections.tsx";
import { sections, type PaneProps, type ShellState } from "./workspace-ui.tsx";

interface ShellProps extends PaneProps {
  deck: boolean;
}

function Navigation(props: PaneProps) {
  const current = () => props.state.workspace?.section || "home";
  return (
    <row id="workspace-nav" role="tablist" width="full" align="center" justify="center"
      gap={2} flexShrink={0} flexWrap={true}>
      <For each={sections}>
        {item => (
          <button id={"nav-" + item.id} role="tab" name={item.label} theme={theme().name} selected={current() === item.id}
            padding={6} radius={9} background={current() === item.id ? theme().tint : theme().paper}
            stateRecipes={interaction()}
            onClick={() => props.request("workspace", { section: item.id })}>
            <label fontSize={13} fontWeight={current() === item.id ? "bold" : "semibold"}
              color={current() === item.id ? theme().ink : theme().muted}>{item.label}</label>
          </button>
        )}
      </For>
    </row>
  );
}

function AppSwitcher(props: ShellProps) {
  const rail = () => props.state.rail && !props.deck;
  return (
    <panel id="shell-nav" direction={rail() ? "column" : "row"}
      flexWrap={!rail()} gap={5} flexShrink={0} overflow={rail() ? "scroll" : undefined}>
      <For each={applications}>
        {item => (
          <column align="center" gap={3} flexShrink={0} width={rail() ? 52 : undefined}>
            <DestinationAction name={item.id} label={item.label} rail={rail()}
              state={props.state} request={props.request} />
            <Animated id={(props.deck ? "deck-indicator-" : "indicator-") + item.id}
              prop="width" width={0} height={props.deck ? 4 : 3} radius={1}
              background="#B7B7BA"
              value={props.state.selected === item.id ? (props.deck ? 18 : 34) : 0}
              duration={props.deck ? 160 : 180} easing="ease_out" />
          </column>
        )}
      </For>
    </panel>
  );
}

function Canvas(props: ShellProps) {
  const home = () => props.state.selected === "home";
  const split = () => home() || props.deck || props.state.skin === "deck";
  const rail = () => props.state.rail && !props.deck && !home();
  return (
    <panel id="shell-layout" direction={rail() ? "row" : "column"} minWidth={0} minHeight={0}
      flex={1} gap={rail() ? 4 : 8}>
      <Show when={!home() && !props.deck}>
        <AppSwitcher deck={props.deck} state={props.state} request={props.request} />
      </Show>
      {/* A rail moves the main axis from vertical to horizontal. Zero the
          main-axis basis only, keeping the actual drawing area stretched. */}
      <row id="shell-workspace" flex={1} minWidth={0} minHeight={0} gap={12}
        width={rail() ? 0 : undefined} height={rail() ? undefined : 0}
        align="stretch" flexWrap={split()} overflow={split() ? "scroll" : undefined}>
        {/* Each pane must scroll independently. A long article must not push
            the second Surface below the fold when the two panes wrap. */}
        <column minWidth={split() ? 254 : 0} minHeight={home() ? 246 : split() ? 162 : 0}
          width={split() ? (home() ? 430 : 260) : undefined} flexGrow={2} flexShrink={1}>
          <column id="app-surface" flex={1} height={0} minHeight={0} minWidth={0}
            background={theme().surface} borderColor={theme().line} borderWidth={1}
            radius={14} padding={rail() ? 4 : 14} overflow="scroll" />
        </column>
        <Show when={split()}>
          <column width={home() ? 294 : 260} minWidth={254} minHeight={162} flexGrow={1} flexShrink={1}>
            <column id="aux-surface" flex={1} height={0} minHeight={0} minWidth={0}
              background={theme().surface} borderColor={theme().line} borderWidth={1}
              radius={14} padding={14} overflow="scroll" />
          </column>
        </Show>
      </row>
      <Show when={!home() && props.deck}>
        <column id="shell-dock" flexShrink={0}>
          <AppSwitcher deck={props.deck} state={props.state} request={props.request} />
        </column>
      </Show>
    </panel>
  );
}

function Footer(props: ShellProps) {
  return (
    <row id="shell-footer" gap={6} align="center" flexWrap={true} flexShrink={0}>
      <column minWidth={0} flex={1} gap={2}>
        <Show when={props.deck}>
          <label id="skin-badge" fontWeight="bold" fontSize={13} color={theme().ink}>Cavetto Deck</label>
        </Show>
        <label id="shell-status" role="status" fontSize={12} color={theme().muted}>
          {props.state.status || "Ready"}
        </label>
      </column>
      <WorkspaceFind state={props.state} request={props.request} />
      <Action id="skin-switch" quiet compact onClick={() => props.deck
        ? props.request("switch_skin", { skin: "columns" })
        : props.request("switch_skin")}>
        {props.deck ? "Standard Shell" : props.state.rail ? "Top tabs" : "Sidebar"}
      </Action>
      <Show when={!props.deck}>
        <Action id="skin-deck" compact onClick={() =>
          props.request("switch_skin", { skin: props.state.skin === "deck" ? "columns" : "deck" })}>
          {props.state.skin === "deck" ? "Single pane" : "Split deck"}
        </Action>
      </Show>
    </row>
  );
}

export function startWorkspace(deck: boolean) {
  start<ShellState>({ rail: false, skin: deck ? "deck" : "columns", selected: "home" }, (state, request) => {
    const mobile = () => ["android", "ios"].includes(state().workspace?.platform || "");
    return (
      <column id="cavetto-shell" width="full" height="full" background={theme().paper}
        padding={8} gap={10}>
        <Show when={!mobile()}>
          <Navigation state={state()} request={request} />
        </Show>
        <column id={deck ? "shell-deck" : "workspace"} flex={1} minWidth={0} minHeight={0} gap={8}>
          <Show when={!state().workspace || state().workspace?.section === "home"}
            fallback={<WorkspaceSection state={state()} request={request} />}>
            <Canvas deck={deck} state={state()} request={request} />
          </Show>
          <Footer deck={deck} state={state()} request={request} />
        </column>
        <Show when={mobile()}>
          <Navigation state={state()} request={request} />
        </Show>
      </column>
    );
  });
}
