// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createMemo, createSignal, For, Show } from "solid-js";
import { Input } from "../../packages/ui-kit/solid/index.js";
import { Action, applications, DestinationAction, Heading, theme, type ShellNavigation, type Theme } from "./app.tsx";

export const sections = [
  { id: "home", label: "Home" },
  { id: "apps", label: "Apps" },
  { id: "activity", label: "Activity" },
  { id: "control", label: "Control" },
  { id: "settings", label: "Settings" },
] as const;

interface Installed {
  id: string;
  label: string;
  version: number;
  enabled: boolean;
  publisher: string | null;
  capabilities?: readonly string[];
  digest?: string | null;
}

interface Mounted {
  name: string;
  version: number;
  bundled?: boolean;
  generation?: string;
  running: boolean;
  visible?: boolean;
}

interface Task {
  id: string;
  phase: string;
  bytes?: number;
}

interface Connection {
  capability: "collect" | "save";
  version: number;
  caller: string;
  provider: string;
  allowed: boolean;
  confirming: boolean;
}

interface Projection {
  section: (typeof sections)[number]["id"];
  platform: string;
  theme: Theme;
  managerAvailable: boolean;
  controlAvailable: boolean;
  installed: readonly Installed[];
  access?: { available: boolean; unreadable: boolean; links: readonly Connection[] };
  apps: readonly Mounted[];
  tasks: readonly Task[] | null;
  revision: number;
  engine?: string;
  prefsError?: boolean;
}

export interface ShellState extends ShellNavigation {
  rail: boolean;
  skin: string;
  workspace?: Projection;
}

export interface PaneProps {
  state: ShellState;
  request: (action: string, data?: Record<string, unknown>) => void;
}

function Box(props: { title: string; children?: unknown }) {
  return (
    <column minWidth={0} width="full" flexShrink={0} padding={14} gap={12} radius={12}
      background={theme().surface} borderColor={theme().line} borderWidth={1}>
      <Heading level={2}>{props.title}</Heading>
      {props.children}
    </column>
  );
}

function InstalledApps(props: PaneProps) {
  const [query, setQuery] = createSignal("");
  const [details, setDetails] = createSignal("");
  const installed = () => props.state.workspace?.installed ?? [];
  const matching = createMemo(() => {
    const term = query().trim().toLowerCase();
    // Preserve catalog positions. Launch gestures are tied to these IDs by Host.
    return installed().map((_, index) => index).filter(index => {
      const app = installed()[index];
      return app && (app.label + " " + app.id).toLowerCase().includes(term);
    });
  });
  return (
    <Box title="Installed apps">
      <Show when={props.state.workspace?.managerAvailable} fallback={
        <label id="apps-manager-unavailable" color={theme().muted}>
          Package management is unavailable in this session.
        </label>
      }>
        <row>
          <Action id="apps-manage" primary onClick={() => props.request("manage_apps")}>Manage packages</Action>
        </row>
      </Show>
      <Show when={installed().length} fallback={
        <label id="apps-empty" color={theme().muted}>No additional apps installed.</label>
      }>
        <Input id="apps-search" theme={theme().name} name="Find installed apps" placeholder="Find by name or app ID"
          value={query()} onInput={value => setQuery(value)} />
        <Show when={!matching().length}>
          <label id="apps-no-match" color={theme().muted}>No matching apps.</label>
        </Show>
        <For each={matching()}>
          {(index: number) => {
            const app = () => installed()[index];
            const expanded = () => details() === app()?.id;
            const canLaunch = () => app()?.enabled && !!app()?.publisher && !!app()?.digest;
            return (
              <column minWidth={0} gap={8}>
                <row gap={8} align="center" flexWrap={true}>
                  <column flexGrow={1} flexShrink={1} width={225} minWidth={0} gap={4}>
                    <Heading level={3}>{app()?.label}</Heading>
                    <label color={theme().muted} fontSize={13}>{app()?.id + " · v" + app()?.version}</label>
                  </column>
                  <Action id={"apps-info-" + index} compact onClick={() =>
                    setDetails(expanded() ? "" : app()?.id ?? "")}>{expanded() ? "Close" : "Details"}</Action>
                  <Show when={canLaunch()} fallback={
                    <label id={"apps-status-" + index} color={theme().warn}>
                      {!app()?.enabled ? "Disabled" : !app()?.publisher ? "Publisher unverified" : "Package unverified"}
                    </label>
                  }>
                    <Action id={"apps-launch-" + index} compact primary onClick={() =>
                      props.request("launch_installed", { id: app()?.id })}>Open</Action>
                  </Show>
                </row>
                <Show when={expanded()}>
                  <column id={"apps-details-" + index} minWidth={0} gap={8} padding={12} radius={10}
                    background={theme().group}>
                    <Heading level={3}>Declared capabilities</Heading>
                    <label id={"apps-capabilities-" + index} fontSize={13} color={theme().ink}>
                      {app()?.capabilities?.join(", ") || (app()?.capabilities ? "None" : "No manifest available.")}
                    </label>
                    <label fontSize={13} color={theme().muted}>
                      The app must receive permission before it can use a requested capability.
                    </label>
                    <label color={theme().muted} fontSize={13}>Publisher key · SHA-256</label>
                    <label id={"apps-publisher-" + index} width="full" color={theme().ink} fontSize={13}>
                      {app()?.publisher?.match(/.{1,16}/g)?.join(" ") || "No verified publisher on record."}
                    </label>
                    <label color={theme().muted} fontSize={13}>Signed package · SHA-256</label>
                    <label id={"apps-digest-" + index} width="full" color={theme().ink} fontSize={13}>
                      {app()?.digest?.match(/.{1,16}/g)?.join(" ") || "No verified package on record."}
                    </label>
                  </column>
                </Show>
              </column>
            );
          }}
        </For>
      </Show>
    </Box>
  );
}

function providerVersion(app: Mounted | undefined) {
  if (!app) return "Unavailable";
  if (app.version) return "Version " + app.version;
  return app.bundled ? "Bundled" : "Development";
}

function Connections(props: PaneProps) {
  const access = () => props.state.workspace?.access;
  return (
    <Box title="App connections">
      <Show when={access()?.unreadable}>
        <label id="provider-access-error" role="alert" color={theme().bad}>
          Connections are paused. Check profile access before reopening Cavetto.
        </label>
      </Show>
      <For each={access()?.links || []}>
        {(link: Connection) => {
          const collect = link.capability === "collect";
          const prefix = "provider-" + link.capability + "-";
          const ask = (change: "allow" | "confirm" | "revoke") =>
            props.request("provider_access", { capability: link.capability, change });
          return (
            <column minWidth={0} gap={8}>
              <row gap={8} align="center" flexWrap={true}>
                <column width={300} minWidth={0} flexGrow={1} flexShrink={1} gap={4}>
                  <Heading level={3}>{collect ? "Reader to Board" : "Board to Files"}</Heading>
                  <label color={theme().muted} fontSize={13}>
                    {link.caller + " → " + link.provider + " · " + link.capability + " v" + link.version}
                  </label>
                </column>
                <label id={prefix + "status"} color={theme().ink} fontSize={13}>
                  {link.allowed ? "Allowed" : "Not allowed"}
                </label>
                <Show when={access()?.available && !link.confirming}>
                  <Show when={link.allowed} fallback={
                    <Action id={prefix + "allow"} compact onClick={() => ask("allow")}>Review access</Action>
                  }>
                    <Action id={prefix + "revoke"} compact danger onClick={() => ask("revoke")}>Revoke</Action>
                  </Show>
                </Show>
              </row>
              <Show when={access()?.available && link.confirming && !link.allowed}>
                <column id={prefix + "review"} minWidth={0} padding={12} gap={10} radius={10} background={theme().group}>
                  <label color={theme().ink}>
                    {collect
                      ? "Allow Board to read the articles you add from Reader, including their titles and text?"
                      : "Allow Files to receive the selected article from Board after you choose a save location?"}
                  </label>
                  <label color={theme().muted} fontSize={13}>
                    Access applies to these installed versions. Revoking it does not delete existing files.
                  </label>
                  <row gap={8} flexWrap={true}>
                    <Action id={prefix + "cancel"} onClick={() => props.request("dismiss_provider_access")}>Cancel</Action>
                    <Action id={prefix + "confirm"} primary onClick={() => ask("confirm")}>
                      {collect ? "Allow sharing" : "Allow saving"}
                    </Action>
                  </row>
                </column>
              </Show>
            </column>
          );
        }}
      </For>
      <Show when={!access()?.available && !access()?.unreadable}>
        <label id="provider-access-readonly" color={theme().muted} fontSize={13}>
          Changing access requires a trusted desktop session.
        </label>
      </Show>
    </Box>
  );
}

function Apps(props: PaneProps) {
  const mounted = (id: string) => props.state.workspace?.apps.find(app => app.name === id);
  return (
    <row flexWrap={true} minWidth={0} width="full" align="start" gap={14} flexShrink={0}>
      <column width={290} minWidth={230} flexGrow={1} flexShrink={1}>
        <Box title="Built in">
          <For each={applications}>
            {item => (
              <row justify="between" align="center" gap={8} flexWrap={true}>
                <DestinationAction name={item.id} label={item.label} state={props.state} request={props.request} />
                <label color={theme().muted} fontSize={13}>
                  {providerVersion(mounted(item.id))}
                </label>
              </row>
            )}
          </For>
        </Box>
      </column>
      <column width={380} minWidth={230} flexGrow={2} flexShrink={1}>
        <InstalledApps state={props.state} request={props.request} />
      </column>
    </row>
  );
}

const phases: Record<string, string> = {
  waiting: "Waiting", preparing: "Preparing", committing: "Writing", verifying: "Verifying",
  cancelling: "Cancelling", saved: "Saved", cancelled: "Cancelled", failed: "Failed", finished: "Finished",
};

function Activity(props: PaneProps) {
  const tasks = () => props.state.workspace?.tasks;
  return (
    <Box title="Recent saves">
      <row gap={10} align="center" flexWrap={true}>
        <Action id="activity-open-files" onClick={() => props.request("files")}>Open Files</Action>
        <column minWidth={178} width={260} flexShrink={1} flexGrow={1}>
          <label width="full" color={theme().muted} fontSize={13}>
            See the latest receipt or cancel a pending save in Files.
          </label>
        </column>
      </row>
      <Show when={tasks()?.length} fallback={
        <label id="activity-empty" color={theme().muted}>
          {tasks() ? "No save tasks in this profile." : "Task history is unavailable."}
        </label>
      }>
        <For each={tasks() ?? []}>
          {(task: Task) => (
            <row gap={10} align="center" flexWrap={true} justify="between">
              <label color={theme().muted} fontSize={13}>{"Save · " + task.id.slice(0, 8)}</label>
              <Show when={task.bytes !== undefined}>
                <label color={theme().muted} fontSize={13}>{task.bytes + " bytes"}</label>
              </Show>
              <label color={task.phase === "failed" ? theme().bad : theme().ink}>
                {phases[task.phase] || task.phase}
              </label>
            </row>
          )}
        </For>
      </Show>
    </Box>
  );
}

function Control(props: PaneProps) {
  const info = () => props.state.workspace;
  return (
    <column gap={16} flexShrink={0}>
      <Box title="Current session">
        <label id="control-runtime" color={theme().ink}>
          {[info()?.platform, info()?.engine].filter(Boolean).join(" · ")}
        </label>
        <label id="control-availability" color={theme().muted}>
          {info()?.controlAvailable ? "Developer control is available." : "Developer control is unavailable."}
        </label>
        <row align="center" gap={10} flexWrap={true}>
          <label id="control-revision" color={theme().muted}>{"Scene revision " + info()?.revision}</label>
          <Action id="control-refresh" compact onClick={() =>
            props.request("workspace", { section: "control" })}>Refresh</Action>
        </row>
      </Box>
      <Box title="Runtime inspector">
        <For each={info()?.apps || []}>
          {(app: Mounted) => (
            <row align="center" gap={10} flexWrap={true}>
              <column flexGrow={1} minWidth={0} width={200} gap={4}>
                <Heading level={3}>{app.name + " · " + providerVersion(app)}</Heading>
                <Show when={app.generation}>
                  <label fontSize={13} color={theme().muted}>{"Generation " + app.generation?.slice(0, 8)}</label>
                </Show>
              </column>
              <label color={theme().muted}>{app.visible ? "On screen" : app.running ? "Running" : "Stopped"}</label>
            </row>
          )}
        </For>
      </Box>
    </column>
  );
}

function Settings(props: PaneProps) {
  const active = () => props.state.workspace?.theme || "dark";
  return (
    <column gap={14} flexShrink={0}>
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
      <Box title="App layout">
        <row gap={6} flexWrap={true}>
          <For each={[["columns", "Tabs"], ["rows", "Sidebar"], ["deck", "Split deck"]] as const}>
            {choice => (
              <Action id={"settings-" + choice[0]} primary={props.state.skin === choice[0]}
                onClick={() => props.request("switch_skin", { skin: choice[0] })}>{choice[1]}</Action>
            )}
          </For>
        </row>
      </Box>
      <Box title="Storage">
        <label fontSize={13} color={theme().muted}>Browse Cavetto Home and check file and app storage.</label>
        <row>
          <Action id="settings-files" onClick={() => props.request("files")}>Open Files</Action>
        </row>
      </Box>
    </column>
  );
}

export function WorkspaceSection(props: PaneProps) {
  const section = () => props.state.workspace?.section;
  return (
    <column id={"workspace-" + section()} flex={1} minHeight={0} minWidth={0}
      gap={18} padding={14} overflow="scroll">
      <Heading>{sections.find(s => s.id === section())?.label}</Heading>
      <Show when={section() === "apps"}>
        <Show when={props.state.workspace?.access}>
          <Connections state={props.state} request={props.request} />
        </Show>
        <Apps state={props.state} request={props.request} />
      </Show>
      <Show when={section() === "activity"}><Activity state={props.state} request={props.request} /></Show>
      <Show when={section() === "control"}><Control state={props.state} request={props.request} /></Show>
      <Show when={section() === "settings"}><Settings state={props.state} request={props.request} /></Show>
    </column>
  );
}
