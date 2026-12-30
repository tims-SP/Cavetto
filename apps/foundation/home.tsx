// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createEffect, createMemo, createSignal, flush, For, Show } from "solid-js";
import { Action, applications, Heading, interaction, start, theme } from "./app.tsx";
import { AppMark, BrandMark } from "./workspace-marks.tsx";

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
  storageDenied?: boolean;
  notice?: string;
  primary?: boolean;
  visit?: string;
  recent?: readonly string[];
  skin?: string;
  unavailable?: readonly string[];
  disabled?: readonly string[];
  failed?: readonly string[];
}

const MAX_WIDGETS = 20;
// Keep the dock balanced at three columns on desktop. A row may wrap
// independently below that minimum, including in narrower embedded surfaces.
const launcherRows = [applications.slice(0, 3), applications.slice(3)];

function target(item: Placement) {
  if (item.contract !== 1) return undefined;
  switch (item.provider.toLowerCase()) {
    case "news": return { id: "reader", label: "Feed reader", hint: "Browse articles and resume reading." };
    case "files": return { id: "files", label: "Cavetto Home", hint: "Open your library or import a file." };
    default: return undefined;
  }
}

start<HomeState>({ placements: [], next_id: 1 }, (state, send, hasPending) => {
  const [editing, setEditing] = createSignal(false);
  // The host republishes after every click, including the first reset click.
  // A return to the same layout after an unmount is a new visit.
  const resetScope = createMemo(() => {
    const { visit, primary, next_id, placements } = state();
    return JSON.stringify([visit, primary, next_id, placements]);
  });
  const [pendingReset, setPendingReset] = createSignal<{ scope: string } | undefined>(() => {
    resetScope();
    return undefined;
  });
  const request: typeof send = (...args) => {
    // An earlier edit cancels the prompt. Once confirmed, keep the reset
    // in the host's single request slot until it is drained.
    if (hasPending("home_reset")) return;
    setPendingReset(undefined);
    send(...args);
  };
  // The first widget becomes an actual selection when editing starts.
  // Reordering the host projection must not silently change the edit target.
  // IDs can be reused when a new visit mounts the same Home VM.
  type Selection = { visit: HomeState["visit"]; id: number };
  const [selection, setSelection] = createSignal<Selection | undefined>(previous => {
    const { placements, visit, storageDenied } = state();
    if (storageDenied) return undefined;
    if (previous && previous.visit === visit && placements.some(item => item.id === previous.id)) {
      return previous;
    }
    const first = placements[0];
    return editing() && first ? { visit, id: first.id } : undefined;
  });
  createEffect(() => state().storageDenied, denied => {
    if (denied) {
      setPendingReset(undefined);
      setSelection(undefined);
      setEditing(false);
    }
  });
  const count = () => state().placements.length;
  const full = () => count() >= MAX_WIDGETS;
  const visible = createMemo(() => state().placements.filter(entry => !entry.hidden));
  const incompatible = createMemo(() => state().placements.filter(item => item.contract !== 1));
  const position = createMemo(() => Math.max(0, state().placements.findIndex(item => item.id === selection()?.id)));
  const selected = () => state().placements[position()];
  const primary = () => state().primary !== false;
  const editingScope = createMemo(() => editing() && !state().storageDenied ? resetScope() : undefined);
  const picker = createMemo(() => {
    const scope = editingScope();
    return scope ? { scope, selected: selection()?.id } : undefined;
  });
  type Picker = NonNullable<ReturnType<typeof picker>>;
  function currentPicker(owner: Picker) {
    flush();
    return picker() === owner && !hasPending("home_reset");
  }
  function add(owner: Picker, provider: "news" | "files") {
    if (currentPicker(owner) && !full()) request("home_add", { provider });
  }
  function move(owner: Picker, step: -1 | 1) {
    if (!currentPicker(owner) || count() < 2) return;
    setPendingReset(undefined);
    const next = state().placements[(position() + step + count()) % count()];
    if (next) setSelection({ visit: state().visit, id: next.id });
  }
  // A new selection of the same ID must retire the original press. A reset
  // can also replace the widget without changing either ID or visit.
  type EditTarget = { selection: Selection; key: string };
  const editTarget = createMemo<EditTarget | undefined>(previous => {
    const current = selection();
    const item = selected();
    if (!editing() || !current || item?.id !== current.id) return;
    const key = JSON.stringify([item.provider, item.contract, item.size, item.hidden]);
    return previous?.selection === current && previous.key === key ? previous : { selection: current, key };
  });
  const edit = (target: EditTarget, edit: string) => {
    flush();
    if (editTarget() === target && editing() && !state().storageDenied) {
      request("home_edit", { edit, id: target.selection.id });
    }
  };
  // The host removes the whole group, including hidden widgets. Its first
  // ID alone cannot identify which layout the user reviewed.
  type RemovalGroup = { scope: string; id: number };
  const removalGroup = createMemo<RemovalGroup | undefined>(previous => {
    const first = incompatible()[0];
    if (!first || !editing() || state().storageDenied) return;
    const scope = resetScope();
    return previous?.scope === scope ? previous : { scope, id: first.id };
  });
  function removeIncompatible(group: RemovalGroup) {
    flush();
    if (removalGroup() === group) {
      request("home_edit", { edit: "remove_incompatible", id: group.id });
    }
  }
  const open = (app: string | undefined) => {
    if (app && primary()) request("open_workspace_app", { app });
  };
  const availability = (app: string) => {
    if (state().unavailable?.includes(app)) return "Not installed";
    if (state().disabled?.includes(app)) return "Disabled";
    if (state().failed?.includes(app)) return "Needs attention";
    return "";
  };
  const recent = createMemo(() => {
    if (!primary()) return [];
    const ids = [...new Set(state().recent ?? [])].slice(0, 3);
    return ids.flatMap(id => applications.filter(app => app.id === id && !availability(id)));
  });
  const layout = () => {
    switch (state().skin) {
      case "rows": return "Sidebar";
      case "columns": return "Tabs";
      case "deck": return "Split deck";
      default: return "";
    }
  };
  const toggle = () => {
    setPendingReset(undefined);
    setEditing(!editing());
  };
  return (
    <column id="home" minWidth={0} width="full" gap={16} flexShrink={0}>
      <row align="center" justify="between" gap={8} flexWrap={true}>
        <row align="center" gap={8}>
          <BrandMark />
          <Heading>{primary() ? "Cavetto" : "Home"}</Heading>
        </row>
        <Show when={!state().storageDenied}>
          <Action id="home-edit" quiet compact onClick={toggle}>{editing() ? "Done" : "Edit canvas"}</Action>
        </Show>
      </row>
      <Show when={primary()}>
        <column id="home-launchers" gap={8} minWidth={0}>
          <For each={launcherRows}>
            {group => (
              <row minWidth={0} width="full" gap={8} flexWrap={true}>
                <For each={group}>
                  {app => (
                    <button id={"nav-" + app.id} role="button" minWidth={82} flex={1} minHeight={86}
                      padding={9} radius={13} background={theme().group}
                      name={app.label} description={availability(app.id)} theme={theme().name}
                      stateRecipes={interaction()} onClick={() => open(app.id)}>
                      <column gap={9} minWidth={0} align="center">
                        <AppMark name={app.id} />
                        <label color={theme().ink} fontSize={15} fontWeight="semibold">{app.label}</label>
                        <Show when={availability(app.id)}>
                          <label color={theme().warn} fontSize={12}>{availability(app.id)}</label>
                        </Show>
                      </column>
                    </button>
                  )}
                </For>
              </row>
            )}
          </For>
        </column>
      </Show>
      <Show when={!state().storageDenied && recent().length && !editing()}>
        <row id="home-recent" gap={8} align="center" flexWrap={true}>
          <label color={theme().muted} fontSize={13}>Recently opened</label>
          <For each={recent()}>
            {app => (
              <Action id={"home-recent-" + app.id} compact onClick={() => open(app.id)}>{app.label}</Action>
            )}
          </For>
        </row>
      </Show>
      <Show when={state().notice}>
        <label id="home-notice" color={theme().warn}>{state().notice}</label>
      </Show>
      <Show when={!state().storageDenied && editing()}>
        <column id="home-editor" gap={12} minWidth={0} radius={12} padding={12} background={theme().group}>
          <Heading level={3}>Edit canvas</Heading>
          <Show when={picker()} keyed>{current => (
            <row gap={6} flexWrap={true}>
              <Action id="home-add-news" disabled={full()} compact onClick={() => add(current, "news")}>Add news</Action>
              <Action id="home-add-files" disabled={full()} compact onClick={() => add(current, "files")}>Add files</Action>
            </row>
          )}</Show>
          <Show when={full()}>
            <label color={theme().warn} fontSize={13}>The canvas holds up to 20 widgets.</label>
          </Show>
          <Show when={removalGroup()} keyed>
            {group => (
              <row flexWrap={true} align="center" gap={6}>
                <Action id="home-remove-incompatible" compact danger onClick={() => removeIncompatible(group)}>
                  {"Remove incompatible widgets (" + incompatible().length + ")"}
                </Action>
                <Show when={incompatible().some(item => item.hidden)}>
                  <label color={theme().warn} fontSize={13}>Includes hidden widgets</label>
                </Show>
              </row>
            )}
          </Show>
          <Show when={selected()}>
            <label id="home-placement" color={theme().ink} fontSize={15}>
              {(position() + 1) + " / " + count() + " · " + selected()?.provider + " · " + selected()?.size
                + (selected()?.hidden ? " · hidden" : "")}
            </label>
            <row gap={6} flexWrap={true}>
              <Show when={picker()} keyed>{current => <>
                <Action id="home-prev" compact disabled={count() < 2} onClick={() => move(current, -1)}>Previous</Action>
                <Action id="home-next" compact disabled={count() < 2} onClick={() => move(current, 1)}>Next</Action>
              </>}</Show>
              <Show when={editTarget()} keyed>
                {current => <>
                  <Action id="home-earlier" compact disabled={position() === 0} onClick={() => edit(current, "earlier")}>Earlier</Action>
                  <Action id="home-later" compact disabled={position() === count() - 1} onClick={() => edit(current, "later")}>Later</Action>
                  <Action id="home-resize" compact onClick={() => edit(current, "resize")}>Resize</Action>
                  <Action id="home-hide" compact onClick={() => edit(current, "hide")}>{selected()?.hidden ? "Show" : "Hide"}</Action>
                  <Action id="home-duplicate" compact disabled={full()} onClick={() => edit(current, "duplicate")}>Duplicate</Action>
                  <Action id="home-remove" compact danger onClick={() => edit(current, "remove")}>Remove</Action>
                </>}
              </Show>
            </row>
          </Show>
          <row gap={6} flexWrap={true}>
            <Show when={pendingReset()} keyed fallback={
              <Show when={picker()} keyed>{current => (
                <Action id="home-reset" quiet compact onClick={() => {
                  if (currentPicker(current) && !pendingReset()) setPendingReset({ scope: current.scope });
                }}>Reset layout</Action>
              )}</Show>
            }>
              {prompt => <>
                <Action id="home-reset-cancel" compact onClick={() => {
                  flush();
                  if (pendingReset() === prompt) setPendingReset(undefined);
                }}>Cancel</Action>
                <Action id="home-reset-confirm" compact danger onClick={() => {
                  flush();
                  if (pendingReset() !== prompt || resetScope() !== prompt.scope
                    || !editing() || state().storageDenied) return;
                  // A failed save republishes the same layout. Let the returned IDs decide selection.
                  request("home_reset");
                }}>Restore default widgets</Action>
              </>}
            </Show>
          </row>
        </column>
      </Show>
      <Show when={!state().storageDenied}>
        <row align="center" justify="between" flexWrap={true} gap={8}>
          <Heading level={2}>Canvas</Heading>
          <label id="home-count" color={theme().muted} fontSize={13}>
            {visible().length + " of " + count() + " visible" + (layout() ? " · " + layout() : "")}
          </label>
        </row>
        <row flexWrap={true} minWidth={0} gap={10}>
          <For each={visible()} fallback={
            <label color={theme().muted}>Choose Edit canvas to show or add a widget.</label>
          }>
            {(item: Placement) => (
              <column id={"home-widget-" + item.id} gap={8} minWidth={152} flexGrow={1} flexShrink={1}
                width={item.size === "Wide" ? 480 : item.size === "Compact" ? 164 : 226}
                padding={14} radius={12} borderColor={theme().line} borderWidth={1} background={theme().paper}>
                <Heading level={3}>{target(item)?.label || "Unavailable widget"}</Heading>
                <Show when={item.size !== "Compact" || !target(item)}>
                  <label color={theme().muted} fontSize={13}>{target(item)?.hint || "Remove this incompatible widget."}</label>
                </Show>
                <Show when={picker() || (primary() && target(item))}>
                  <row align="center" gap={6} flexWrap={true}>
                    <Show when={picker()} keyed>
                      {current => {
                        const number = () => state().placements.findIndex(entry => entry.id === item.id) + 1;
                        return current.selected === item.id
                          ? <label id={"home-editing-" + item.id} color={theme().ink} fontSize={13} fontWeight="semibold">{"Editing " + number()}</label>
                          : <Action id={"home-select-" + item.id} quiet compact onClick={() => {
                            if (!currentPicker(current) || !visible().some(entry => entry.id === item.id)) return;
                            setPendingReset(undefined);
                            setSelection({ visit: state().visit, id: item.id });
                          }}>{"Edit " + number()}</Action>;
                      }}
                    </Show>
                    <Show when={primary() && target(item) && resetScope()} keyed>
                      {scope => <Action id={"home-open-" + item.id} compact onClick={() => {
                        flush();
                        if (scope === resetScope() && !state().storageDenied) open(target(item)?.id);
                      }}>Open</Action>}
                    </Show>
                  </row>
                </Show>
              </column>
            )}
          </For>
        </row>
      </Show>
      <Show when={state().status && state().status !== "Ready"}>
        <label id="home-status" role="status" color={theme().muted} fontSize={13}>{state().status}</label>
      </Show>
    </column>
  );
});
