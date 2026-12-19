// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createSignal, For, Show } from "solid-js";
import { Action, Heading, theme } from "./app.tsx";
import { Apps } from "./workspace-apps.tsx";
import { Box, providerVersion, sections, type Mounted, type PaneProps, type Task } from "./workspace-ui.tsx";

const phases: Record<string, string> = {
  waiting: "Waiting for the library", preparing: "Preparing", committing: "Writing", verifying: "Verifying",
  cancelling: "Cancelling", saved: "Saved", cancelled: "Cancelled", failed: "Failed", finished: "Finished",
  conflict: "Name already in use", unknown: "Check Files", recovered: "Recovered after interruption",
};
const tips: Record<string, string> = {
  saved: "Open Files and choose Show receipt to see the saved file and its SHA-256.",
  recovered: "The contents were verified after an interruption. The original save was not confirmed.",
  cancelled: "The save was cancelled.",
  conflict: "The existing file is unchanged. Choose another destination to save a copy.",
  unknown: "Check the destination before retrying. The latest save could not be verified.",
  failed: "The save failed. Check access and available storage before retrying.",
};
const pageSize = 8;

function Activity(props: PaneProps) {
  const tasks = () => props.state.workspace?.tasks;
  const latest = () => props.state.workspace?.latestSave;
  const [offset, setOffset] = createSignal(0);
  const [issues, setIssues] = createSignal(false);
  const warning = (phase: string) => ["failed", "unknown", "conflict"].includes(phase);
  const filtered = () => (tasks() || []).filter(task => !issues() || warning(task.phase));
  const pages = () => Math.ceil(filtered().length / pageSize);
  const page = () => Math.min(offset(), Math.max(0, pages() - 1));
  const toggle = () => {
    setOffset(0);
    setIssues(!issues());
  };
  return (
    <column gap={14} minWidth={0} flexShrink={0}>
      <Box title="Latest result">
        <Show when={latest()} fallback={
          <label id="activity-result-empty" color={theme().muted}>
            Open Files to see the latest receipt or cancel a pending save.
          </label>
        }>
          {result => (
            <column gap={6} minWidth={0}>
              <label id="activity-result" role="status" color={warning(result().status) ? theme().warn : theme().ink}>
                {(phases[result().status] || result().status)
                  + (result().bytes === undefined ? "" : " · " + result().bytes + " bytes")}
              </label>
              <label id="activity-tip" color={theme().muted} width="full">{tips[result().status]}</label>
            </column>
          )}
        </Show>
        <row>
          <Action id="activity-open-files" onClick={() => props.request("files")}>Open Files</Action>
        </row>
      </Box>
      <Box title="Save history">
        <Show when={tasks()?.length} fallback={
          <label id="activity-empty" color={theme().muted}>
            {tasks() ? "No save tasks in this profile." : "Task history is unavailable."}
          </label>
        }>
          <row gap={8} align="center" flexWrap={true}>
            <Action id="activity-filter" compact primary={issues()} onClick={toggle}>
              {issues() ? "Show all saves" : "Show issues"}
            </Action>
            <label id="activity-count" fontSize={13} color={theme().muted}>
              {filtered().length + (filtered().length === 1 ? " task" : " tasks")}
            </label>
          </row>
          <Show when={!filtered().length}>
            <label id="activity-no-issues" color={theme().muted}>No issues in the available history.</label>
          </Show>
          <For each={filtered().slice(page() * pageSize, (page() + 1) * pageSize)}>
            {(task: Task) => (
              <row gap={10} align="center" flexWrap={true} justify="between">
                <label color={theme().muted} fontSize={13}>{"Save · " + task.id.slice(0, 8)}</label>
                <Show when={task.bytes !== undefined}>
                  <label color={theme().muted} fontSize={13}>
                    {task.prepared !== undefined && ["waiting", "preparing", "committing", "cancelling"].includes(task.phase)
                      ? task.prepared + " / " + task.bytes + " bytes" : task.bytes + " bytes"}
                  </label>
                </Show>
                <label color={warning(task.phase) ? theme().warn : theme().ink}>
                  {phases[task.phase] || task.phase}
                </label>
              </row>
            )}
          </For>
          <Show when={pages() > 1}>
            <row gap={10} align="center" flexWrap={true}>
              <Action id="activity-prev" disabled={page() === 0} compact onClick={() => setOffset(page() - 1)}>
                Newer
              </Action>
              <label id="activity-page" color={theme().muted}>{page() + 1 + " / " + pages()}</label>
              <Action id="activity-next" disabled={page() + 1 === pages()} compact onClick={() => setOffset(page() + 1)}>
                Older
              </Action>
            </row>
          </Show>
        </Show>
      </Box>
    </column>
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
      <row align="center" justify="between" gap={8} flexShrink={0} flexWrap={true}>
        <Heading>{sections.find(s => s.id === section())?.label}</Heading>
        <Show when={section() === "apps" && props.state.workspace?.managerAvailable}>
          <Show when={!props.state.workspace?.managerOpen} fallback={
            <label id="apps-manager-open" role="status" color={theme().muted}>Manager open in this workspace</label>
          }>
            <Action id="apps-manage" compact primary onClick={() => props.request("manage_apps")}>
              Manage packages
            </Action>
          </Show>
        </Show>
      </row>
      <Show when={section() === "apps"}>
        <Apps state={props.state} request={props.request} />
      </Show>
      <Show when={section() === "activity"}><Activity state={props.state} request={props.request} /></Show>
      <Show when={section() === "control"}><Control state={props.state} request={props.request} /></Show>
      <Show when={section() === "settings"}><Settings state={props.state} request={props.request} /></Show>
    </column>
  );
}
