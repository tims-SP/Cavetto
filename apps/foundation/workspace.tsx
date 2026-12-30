// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createSignal, flush, For, Show } from "solid-js";
import { Animated } from "../../packages/ui-kit/solid/motion.jsx";
import { WorkspaceAction as Action, applications, DestinationAction, interaction, start, theme } from "./app.tsx";
import { WorkspaceFind } from "./workspace-find.tsx";
import { createActivityPages, RecentSaves, WorkspaceSection } from "./workspace-sections.tsx";
import { Box, runningSummary, runtimeLabel, sections, type PaneProps, type ShellState } from "./workspace-ui.tsx";

interface ShellProps extends PaneProps {
  deck: boolean;
}

function Navigation(props: PaneProps) {
  const current = () => {
    const section = props.state.workspace?.section ?? "home";
    return section === "home" && props.state.selected !== "home" ? undefined : section;
  };
  return (
    <row id="workspace-nav" role="tablist" width="full" align="center" justify="center"
      gap={2} flexShrink={0} flexWrap={true}>
      <For each={sections}>
        {item => (
          <button id={"nav-" + item.id} role="tab" name={item.label} theme={theme().name} selected={current() === item.id}
            padding={6} minHeight={40} maxWidth={104} flexGrow={1} flexShrink={1} radius={15}
            background={current() === item.id ? theme().tint : theme().paper}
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

function SessionSummary(props: PaneProps) {
  const session = () => props.state.workspace;
  const providers = () => session()?.apps ?? [];
  return (
    <Box title="Current session">
      <label id="home-runtime" color={theme().ink} width="full" fontSize={14}>
        {runtimeLabel(session())}
      </label>
      <Show when={providers().length}>
        <row align="center" justify="between" flexWrap={true} gap={8}>
          <label color={theme().muted} fontSize={14}>Built-in apps</label>
          <label id="home-running" color={theme().ink} fontSize={14}>{runningSummary(providers())}</label>
        </row>
      </Show>
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <label color={theme().muted} fontSize={14}>Developer control</label>
        <label id="home-control-state" color={theme().ink} fontSize={14}>
          {session()?.controlAvailable ? "Available" : "Unavailable"}
        </label>
      </row>
      <row gap={8} flexWrap={true}>
        <Action id="home-apps" compact onClick={() => props.request("workspace", { section: "apps" })}>
          View apps
        </Action>
        <Action id="home-control" compact onClick={() => props.request("workspace", { section: "control" })}>
          Inspect runtime
        </Action>
      </row>
    </Box>
  );
}

function Canvas(props: ShellProps) {
  const home = () => props.state.selected === "home";
  const split = () => home() || props.deck || props.state.skin === "deck";
  const rail = () => props.state.rail && !props.deck && !home();
  // Rune retains a scroll offset by node. Replace just the scrollports on
  // destination changes, keeping the navigation, layout and running apps.
  function Surface(slot: { id: "app-surface" | "aux-surface" }) {
    return <Show when={props.state.selected} keyed>
      {selected => <column id={slot.id} flex={selected === "home" ? undefined : 1}
        height={selected === "home" ? undefined : 0} minHeight={0} minWidth={0}
        background={theme().surface} borderColor={theme().line} borderWidth={1}
        radius={14} padding={slot.id === "app-surface" && rail() ? 4 : 14}
        overflow={selected === "home" ? undefined : "scroll"} />}
    </Show>;
  }
  return (
    <panel id="shell-layout" direction={rail() ? "row" : "column"} minWidth={0} minHeight={0}
      align={home() ? "center" : "stretch"}
      flex={1} gap={rail() ? 4 : 8}>
      <Show when={!home() && !props.deck}>
        <AppSwitcher deck={props.deck} state={props.state} request={props.request} />
      </Show>
      {/* A wrapped deck can scroll the whole row past the main app. Give
          each destination its own row only where that outer scroll exists.
          A rail flips the main axis. Only zero the basis on that axis. */}
      <Show when={split() ? props.state.selected : "apps"} keyed>
        {mode => (
          <row id="shell-workspace" flex={1} minWidth={0} minHeight={0} gap={12}
            width={mode === "home" ? "full" : rail() ? 0 : undefined} height={rail() ? undefined : 0}
            maxWidth={mode === "home" ? 1190 : undefined}
            align={mode === "home" ? "start" : "stretch"} flexWrap={split()} overflow={split() ? "scroll" : undefined}>
            {/* Home forms one continuous canvas, including a wrapped Board.
                Split applications retain independent scroll positions. */}
            <column minWidth={split() ? 254 : 0} minHeight={split() && !home() ? 162 : 0}
              gap={home() ? 12 : 0} width={split() ? (home() ? 430 : 260) : undefined} flexGrow={2} flexShrink={1}>
              <Surface id="app-surface" />
              <Show when={home() && props.state.workspace}>
                <RecentSaves state={props.state} request={props.request} />
              </Show>
            </column>
            <Show when={split()}>
              <column width={home() ? 294 : 260} minWidth={254} minHeight={162} flexGrow={1} flexShrink={1} gap={12}>
                <Surface id="aux-surface" />
                <Show when={home() && props.state.workspace}>
                  <SessionSummary state={props.state} request={props.request} />
                </Show>
              </column>
            </Show>
          </row>
        )}
      </Show>
      <Show when={!home() && props.deck}>
        <column id="shell-dock" flexShrink={0}>
          <AppSwitcher deck={props.deck} state={props.state} request={props.request} />
        </column>
      </Show>
    </panel>
  );
}

function Footer(props: ShellProps & { onInstalledSearch: (term: string) => void }) {
  // A press is valid only for the layout change shown when it began.
  const layout = () => props.deck ? "standard" : props.state.rail ? "tabs" : "sidebar";
  const pane = () => props.state.skin === "deck" ? "columns" : "deck";
  const review = () => {
    const { selected, workspace } = props.state;
    return workspace?.section === "home" && workspace.blockedConnection
      && JSON.stringify([selected, workspace.blockedConnection]);
  };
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
      <Show when={review()} keyed>
        {target => (
          <Action id="shell-connections" compact onClick={() => {
            flush();
            if (review() === target) props.request("workspace", { section: "apps" });
          }}>
            {props.state.workspace?.blockedConnection === "save" ? "Review saving access" : "Review sharing access"}
          </Action>
        )}
      </Show>
      <WorkspaceFind state={props.state} request={props.request} onInstalledSearch={props.onInstalledSearch} />
      <Show when={layout()} keyed>
        {target => <Action id="skin-switch" quiet compact onClick={() => {
          if (target !== layout()) return;
          if (props.deck) props.request("switch_skin", { skin: "columns" });
          else props.request("switch_skin");
        }}>{target === "standard" ? "Standard Shell" : target === "tabs" ? "Top tabs" : "Sidebar"}</Action>}
      </Show>
      <Show when={!props.deck && pane()} keyed>
        {skin => <Action id="skin-deck" compact onClick={() => {
          if (!props.deck && skin === pane()) props.request("switch_skin", { skin });
        }}>{skin === "columns" ? "Single pane" : "Split deck"}</Action>}
      </Show>
    </row>
  );
}

export function startWorkspace(deck: boolean) {
  start<ShellState>({ rail: false, skin: deck ? "deck" : "columns", selected: "home" }, (state, send) => {
    const activity = createActivityPages();
    // Keep the term local to Shell. Only the existing Apps navigation
    // request crosses to the Host, which owns catalog visibility and launch.
    const [search, setSearch] = createSignal<{ term: string } | null>(previous => {
      const workspace = state().workspace;
      return workspace?.section === "apps" && workspace.managerAvailable ? previous ?? null : null;
    });
    const searchInstalled = (term: string) => {
      // A second submission of the same term replaces local edits in Apps.
      setSearch({ term });
      send("workspace", { section: "apps" });
    };
    const request: PaneProps["request"] = (action, data) => {
      if (action === "workspace" && data?.section === "apps"
          && state().workspace?.section !== "apps") setSearch(null);
      send(action, data);
    };
    const mobile = () => ["android", "ios"].includes(state().workspace?.platform || "");
    return (
      <column id="cavetto-shell" width="full" height="full" background={theme().paper}
        padding={8} gap={10}>
        <Show when={!mobile()}>
          <Navigation state={state()} request={request} />
        </Show>
        <column id={deck ? "shell-deck" : "workspace"} flex={1} minWidth={0} minHeight={0} gap={8}>
          <Show when={!state().workspace || state().workspace?.section === "home"}
            fallback={<WorkspaceSection state={state()} request={request} activity={activity}
              installedSearch={search()} clearSearch={() => setSearch(null)} />}>
            <Canvas deck={deck} state={state()} request={request} />
          </Show>
          <Footer deck={deck} state={state()} request={request} onInstalledSearch={searchInstalled} />
        </column>
        <Show when={mobile()}>
          <Navigation state={state()} request={request} />
        </Show>
      </column>
    );
  });
}
