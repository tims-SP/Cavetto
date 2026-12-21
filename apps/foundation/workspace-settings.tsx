// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createSignal, For, Show } from "solid-js";
import { Action, theme } from "./app.tsx";
import { Box, providerVersion, runningSummary, runtimeLabel, type PaneProps } from "./workspace-ui.tsx";

const layouts = [["columns", "Tabs"], ["rows", "Sidebar"], ["deck", "Split deck"]] as const;
const sections = [
  { id: "privacy", title: "Privacy & security" },
  { id: "runtime", title: "Runtime & resources" },
  { id: "services", title: "Services & connections" },
  { id: "about", title: "About & recovery" },
] as const;

function MoreSettings(props: PaneProps) {
  const [section, setSection] = createSignal<(typeof sections)[number]>();
  const session = () => props.state.workspace;
  const shell = () => session()?.apps.find(app => app.name === "shell" || app.name === "shell-deck");
  const go = (section: "apps" | "control" | "activity") => props.request("workspace", { section });
  return (
    <Box title={section()?.title || "This workspace"}>
      <Show when={section()} fallback={
        <For each={sections}>
          {entry => (
            <Action id={"settings-open-" + entry.id} fullWidth onClick={() => setSection(entry)}>
              {entry.title}
            </Action>
          )}
        </For>
      }>
        {entry => (
          <column id={"settings-view-" + entry().id} gap={12} minWidth={0}>
            <row>
              <Action id="settings-back" compact onClick={() => setSection(undefined)}>Back to settings</Action>
            </row>
            <Show when={entry().id === "privacy"}>
              <label color={theme().muted} width="full">
                An app can declare a capability without receiving permission. Review its details in Apps.
              </label>
              <label color={theme().muted} width="full">
                On desktop, use App connections to review sharing between Reader, Board and Files.
              </label>
              <row>
                <Action id="settings-privacy-apps" onClick={() => go("apps")}>Review apps</Action>
              </row>
            </Show>
            <Show when={entry().id === "runtime"}>
              <label color={theme().ink} width="full">{runtimeLabel(session())}</label>
              <Show when={session()?.apps.length}>
                <label color={theme().muted}>{runningSummary(session()?.apps ?? [])}</label>
              </Show>
              <row gap={8} flexWrap={true}>
                <Action id="settings-runtime-control" onClick={() => go("control")}>Inspect runtime</Action>
                <Action id="settings-runtime-files" onClick={() => props.request("files")}>Check storage</Action>
              </row>
            </Show>
            <Show when={entry().id === "services"}>
              <label id="settings-control-status" width="full" color={theme().ink}>
                {session()?.controlAvailable ? "Developer control is available." : "Developer control is unavailable."}
              </label>
              <label id="settings-manager-status" width="full" color={theme().ink}>
                {!session()?.managerAvailable ? "Package manager unavailable."
                  : session()?.managerOpen ? "Package manager open." : "Package manager available."}
              </label>
              <row flexWrap={true} gap={8}>
                <Action id="settings-services-control" onClick={() => go("control")}>View session</Action>
                <Show when={session()?.managerAvailable}>
                  <Action id="settings-services-apps" onClick={() => go("apps")}>View apps</Action>
                </Show>
              </row>
            </Show>
            <Show when={entry().id === "about"}>
              <label id="settings-platform" width="full" color={theme().ink}>{"Cavetto · " + runtimeLabel(session())}</label>
              <Show when={shell()}>
                {app => <label color={theme().muted}>{"Shell · " + providerVersion(app())}</label>}
              </Show>
              <label color={theme().muted} width="full">
                After an interruption, review the latest save before trying again. Check Apps for unavailable releases.
              </label>
              <row gap={8} flexWrap={true}>
                <Action id="settings-recovery-activity" onClick={() => go("activity")}>Review saves</Action>
                <Action id="settings-recovery-apps" onClick={() => go("apps")}>Check apps</Action>
              </row>
            </Show>
          </column>
        )}
      </Show>
    </Box>
  );
}

export function Settings(props: PaneProps) {
  const active = () => props.state.workspace?.theme || "dark";
  return (
    <row width="full" minWidth={0} flexWrap={true} gap={14} align="start" flexShrink={0}>
      <column width={340} minWidth={224} flexGrow={1} flexShrink={1} gap={14}>
        <Box title="Appearance">
          <label id="appearance-summary" color={theme().muted}>
            {active() === "light" ? "Light theme" : "Dark theme"}
          </label>
          <row gap={6} flexWrap={true}>
            <Action id="theme-dark" primary={active() === "dark"}
              onClick={() => props.request("appearance", { theme: "dark" })}>Dark</Action>
            <Action id="theme-light" primary={active() === "light"}
              onClick={() => props.request("appearance", { theme: "light" })}>Light</Action>
          </row>
          <Show when={props.state.workspace?.prefsError}>
            <label id="appearance-error" color={theme().bad}>Cannot save appearance. Check profile access.</label>
          </Show>
        </Box>
        <Box title="General">
          <label color={theme().muted}>App layout</label>
          <row gap={6} flexWrap={true}>
            <For each={layouts}>
              {choice => (
                <Action id={"settings-" + choice[0]} primary={props.state.skin === choice[0]}
                  onClick={() => props.request("switch_skin", { skin: choice[0] })}>{choice[1]}</Action>
              )}
            </For>
          </row>
        </Box>
      </column>
      <column width={366} minWidth={224} flexGrow={1} flexShrink={1} gap={14}>
        <Box title="Storage & data">
          <label width="full" fontSize={13} color={theme().muted}>Browse Cavetto Home and check file and app storage.</label>
          <row flexWrap={true} gap={8}>
            <Action id="settings-files" onClick={() => props.request("files")}>Open Files</Action>
            <Action id="settings-history" onClick={() => props.request("workspace", { section: "activity" })}>
              Save history
            </Action>
          </row>
        </Box>
        <MoreSettings state={props.state} request={props.request} />
      </column>
    </row>
  );
}
