// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createMemo, createSignal, flush, For, Show } from "solid-js";
import { WorkspaceAction as Action, applications, Heading, theme } from "./app.tsx";
import { Apps, type AppsProps } from "./workspace-apps.tsx";
import { AccessReview, Settings, type ReviewCapability } from "./workspace-settings.tsx";
import {
  Box, canOpenApplication, providerVersion, runtimeIdentity, runtimeLabel, sections,
  type Mounted, type PaneProps, type Task,
} from "./workspace-ui.tsx";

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

function warning(phase: string) {
  return ["failed", "unknown", "conflict"].includes(phase);
}

function phaseLabel(phase: string, filesAvailable: boolean) {
  if (phase === "unknown" && !filesAvailable) return "Unverified";
  return phases[phase] || phase;
}

function resultLabel(result: { status: string; bytes?: number }, filesAvailable: boolean) {
  return phaseLabel(result.status, filesAvailable)
    + (result.bytes === undefined ? "" : " · " + result.bytes + " bytes");
}

function pending(phase: string) {
  return ["waiting", "preparing", "committing", "verifying", "cancelling"].includes(phase);
}

function SaveRow(props: {
  task: Task;
  filesAvailable: boolean;
  id?: string;
  follow?: { target: string; review: boolean; select: (target: string) => void } | undefined;
  selected?: boolean;
}) {
  const size = () => {
    const { prepared, phase, bytes } = props.task;
    if (bytes === undefined) return "";
    const progress = prepared !== undefined && pending(phase);
    return (progress ? prepared + " / " : "") + bytes + " bytes";
  };
  return (
    <row id={props.id} gap={8} align="center" flexWrap={true} justify="between">
      <row gap={8} align="center" minWidth={0} flexShrink={1}>
        <column width={7} height={7} radius={4} flexShrink={0}
          background={warning(props.task.phase) ? theme().warn : theme().muted} />
        <label color={warning(props.task.phase) ? theme().warn : theme().ink} fontSize={14} flexShrink={1}>
          {phaseLabel(props.task.phase, props.filesAvailable)}
        </label>
      </row>
      <Show when={!props.id}>
        <label color={theme().muted} fontSize={13}>{"Save · " + props.task.id.slice(0, 8)}</label>
      </Show>
      <Show when={size()}>
        <label color={theme().muted} fontSize={13}>{size()}</label>
      </Show>
      <Show when={props.follow?.target} keyed>
        {target => (
          <Action id={"activity-follow-" + props.task.id} compact disabled={!!props.selected}
            onClick={() => {
              const follow = props.follow;
              if (follow?.target === target) follow.select(target);
            }}>
            {pending(props.task.phase) ? (props.selected ? "Following" : "Follow")
              : (props.selected ? "Selected" : props.follow?.review ? "Review update" : "Select")}
          </Action>
        )}
      </Show>
    </row>
  );
}

export function RecentSaves(props: PaneProps) {
  const tasks = () => props.state.workspace?.tasks;
  const limited = () => props.state.workspace?.saveHistoryLimited;
  const filesAvailable = () => canOpenApplication(props.state, "files");
  const readerAvailable = () => canOpenApplication(props.state, "reader");
  return (
    <column id="home-saves" width="full" minWidth={0} flexShrink={0} padding={14} gap={12} radius={14}
      background={theme().surface} borderColor={theme().line} borderWidth={1}>
      <row justify="between" align="center" flexWrap={true} gap={6}>
        <Heading level={2}>Recent saves</Heading>
        <Action id="home-activity" quiet compact onClick={() => props.request("workspace", { section: "activity" })}>
          View activity
        </Action>
      </row>
      <Show when={tasks()?.length} fallback={
        <column gap={6} minWidth={0}>
          <Show when={tasks() && limited()}>
            <label color={theme().ink} width="full" fontSize={14}>Check Activity for the latest result.</label>
            <label color={theme().muted} width="full" fontSize={13}>
              {filesAvailable() ? "Some saves are only visible in Activity and Files."
                : "Some saves are only visible in Activity."}
            </label>
          </Show>
          <Show when={!tasks()}>
            <label color={theme().muted} fontSize={14}>Task history is unavailable.</label>
          </Show>
          <Show when={tasks() && !limited()}>
            <label color={theme().ink} fontSize={14}>No saves yet.</label>
            <label color={theme().muted} width="full" fontSize={13}>
              {readerAvailable() && filesAvailable() && canOpenApplication(props.state, "board")
                ? "Add an article from Reader to your board, then choose Save as."
                : "Saving an article requires Reader, Board and Files. Check their status in Apps."}
            </label>
          </Show>
        </column>
      }>
        <For each={tasks()?.slice(0, 3)}>
          {(task, index) => <SaveRow id={"home-save-" + index()} task={task} filesAvailable={filesAvailable()} />}
        </For>
      </Show>
      <row gap={8} flexWrap={true}>
        <Show when={tasks()?.length === 0 && !limited()}>
          <Action id="home-save-reader" compact disabled={!readerAvailable()}
            onClick={() => props.request("reader")}>Open Reader</Action>
        </Show>
        <Action id="home-save-files" compact disabled={!filesAvailable()}
          onClick={() => props.request("files")}>Open Files</Action>
      </row>
    </column>
  );
}

// Only pagination and filters persist. The host owns task selection.
export function createActivityPages() {
  const [allPage, setAllPage] = createSignal(0);
  const [issuesPage, setIssuesPage] = createSignal(0);
  const [issues, setIssues] = createSignal(false);
  let visit = 0;
  return {
    beginVisit() {
      const current = ++visit;
      return () => current === visit;
    },
    issues,
    toggle: () => setIssues(!issues()),
    current: () => issues() ? issuesPage() : allPage(),
    showAll(next: number) {
      setAllPage(next);
      setIssues(false);
    },
    select(next: number) {
      if (issues()) setIssuesPage(next);
      else setAllPage(next);
    },
  };
}

interface ActivityProps { activity: ReturnType<typeof createActivityPages>; }

function Activity(props: PaneProps & ActivityProps) {
  const currentVisit = props.activity.beginVisit();
  const active = () => currentVisit() && props.state.workspace?.section === "activity";
  const tasks = () => props.state.workspace?.tasks;
  const latest = () => props.state.workspace?.latestSave;
  const filesAvailable = () => canOpenApplication(props.state, "files");
  const watch = () => props.state.workspace?.activityWatch;
  // Native providers project short display labels. Two different tasks
  // can share one, including a task on another page of the same history.
  const unique = createMemo(() => {
    const byId = new Map<string, Task | undefined>();
    for (const task of tasks() || []) byId.set(task.id, byId.has(task.id) ? undefined : task);
    return byId;
  });
  const selected = () => {
    const id = watch()?.selected;
    return id ? unique().get(id) : undefined;
  };
  const provider = (name: "files" | "board") => {
    const app = props.state.workspace?.apps.find(item => item.name === name);
    return app && [app.generation, app.codeRevision, app.version, app.running];
  };
  // History can reopen Board. A new save still needs confirmation in Files.
  const reviewTarget = () => {
    const task = selected();
    const rows = tasks();
    return task && rows && !watch()?.error && task.id === rows[0]?.id
      && (task.phase === "conflict" || task.phase === "failed")
      && latest()?.status === task.phase && !rows.some(row => pending(row.phase))
      && filesAvailable() && canOpenApplication(props.state, "board")
      && JSON.stringify([task.id, task.revision, task.phase, provider("files"), provider("board")]);
  };
  const issues = () => props.activity.issues();
  const filtered = () => (tasks() || []).filter(task => !issues() || warning(task.phase));
  const pages = () => Math.ceil(filtered().length / pageSize);
  const page = () => Math.min(props.activity.current(), Math.max(0, pages() - 1));
  const visible = () => filtered().slice(page() * pageSize, (page() + 1) * pageSize);
  // A different set of saves can occupy exactly the same number of pages.
  // Keep controls mounted across an unchanged projection and retire them when
  // their filter, page, provider or ordered task identities change.
  const pageTarget = createMemo(() => JSON.stringify([provider("files"), filesAvailable(), issues(), page(),
    tasks()?.map(task => [task.id, task.revision, task.phase])]));
  const reviewUpdate = (id: string) => watch()?.review === id && unique().get(id)?.phase === "saved";
  const followTarget = (id: string) => JSON.stringify([pageTarget(), id, reviewUpdate(id)]);
  const revealTarget = () => {
    const workspace = props.state.workspace;
    const task = selected();
    const rows = tasks();
    if (workspace?.section !== "activity" || !watch()?.updated || watch()?.error
      || !task || !rows || task.revision === undefined || pending(task.phase)
      || visible().some(row => row.id === task.id)) return undefined;
    return JSON.stringify([workspace.revision, pageTarget(), task.id, props.activity.current()]);
  };
  function reveal(target: string) {
    flush();
    if (!active() || target !== revealTarget()) return;
    const index = tasks()?.findIndex(row => row.id === watch()?.selected);
    if (index !== undefined && index >= 0) props.activity.showAll(Math.floor(index / pageSize));
  }
  function follow({ id, revision }: Task, target: string) {
    flush();
    if (active() && filesAvailable() && watch() && watch()?.selected !== id
      && target === followTarget(id) && revision !== undefined && unique().get(id)?.revision === revision
      && visible().some(task => task.id === id && task.revision === revision)) {
      props.request("follow_activity_task", { id, revision });
    }
  }
  // Release a press only against the filter and destination that received it.
  const pagination = () => pages() > 1 && pageTarget();
  function turn(target: string, delta: number) {
    flush();
    if (!active() || target !== pagination()) return;
    props.activity.select(Math.max(0, Math.min(page() + delta, pages() - 1)));
  }
  return (
    <column gap={14} minWidth={0} flexShrink={0}>
      <Box title="Latest result">
        <Show when={latest()} fallback={
          <label id="activity-result-empty" color={theme().muted}>
            {filesAvailable() ? "Open Files to see the latest receipt or cancel a pending save."
              : "No recent result is available."}
          </label>
        }>
          {result => (
            <column gap={6} minWidth={0}>
              <label id="activity-result" role="status" color={warning(result().status) ? theme().warn : theme().ink}>
                {resultLabel(result(), filesAvailable())}
              </label>
              <label id="activity-tip" color={theme().muted} width="full">
                {!filesAvailable() && result().status === "saved" ? "The save completed." : tips[result().status]}
              </label>
            </column>
          )}
        </Show>
        <row gap={8} flexWrap={true} align="center">
          <Action id="activity-open-files" disabled={!filesAvailable()}
            onClick={() => props.request("files")}>Open Files</Action>
          <Show when={!filesAvailable()}>
            <label id="activity-files-unavailable" role="status" color={theme().muted} width="full">
              Files is unavailable. Check its status in Apps.
            </label>
          </Show>
        </row>
      </Box>
      <Box title="Save history">
        <Show when={watch()?.error}>
          <label id="activity-watch-error" color={theme().warn} role="status" width="full">
            {selected() ? "Could not update this save. Leave and reopen Activity to check again."
              : "Could not follow this save. Select a task in the current list."}
          </label>
        </Show>
        <Show when={selected()}>
          {task => (
            <label id={watch()?.updated ? "activity-watch-update" : "activity-watch-selected"}
              color={warning(task().phase) ? theme().warn : theme().ink} role="status" width="full">
              {(watch()?.updated ? "Save updated" : pending(task().phase) ? "Following" : "Selected")
                + " · " + task().id + " · " + phaseLabel(task().phase, filesAvailable())}
            </label>
          )}
        </Show>
        <Show when={revealTarget()} keyed>
          {target => (
            <Action id="activity-show-updated" compact onClick={() => reveal(target)}>
              Show updated save
            </Action>
          )}
        </Show>
        <Show when={reviewTarget()} keyed>
          {target => (
            <row gap={10} flexWrap={true} align="center">
              <Action id="activity-review-board" compact onClick={() => {
                flush();
                if (active() && reviewTarget() === target) props.request("board");
              }}>Review on Board</Action>
              <label minWidth={180} flex={1} color={theme().muted} fontSize={13}>
                To try again, choose an article, use Save as… and confirm a destination in Files.
              </label>
            </row>
          )}
        </Show>
        <Show when={tasks()?.length} fallback={
          <label id="activity-empty" color={theme().muted}>
            {!tasks() ? "Task history is unavailable."
              : latest() ? "No other entries to show." : "No save tasks in this profile."}
          </label>
        }>
          <row gap={8} align="center" flexWrap={true}>
            <Show when={pageTarget()} keyed>
              {target => (
                <Action id="activity-filter" compact primary={issues()} onClick={() => {
                  flush();
                  if (active() && tasks()?.length && target === pageTarget()) props.activity.toggle();
                }}>
                  {issues() ? "Show all saves" : "Show issues"}
                </Action>
              )}
            </Show>
            <label id="activity-count" fontSize={13} color={theme().muted}>
              {filtered().length + (filtered().length === 1 ? " task" : " tasks")}
            </label>
          </row>
          <Show when={!filtered().length}>
            <label id="activity-no-issues" color={theme().muted}>No issues in the available history.</label>
          </Show>
          <For each={visible()}>
            {task => (
              <SaveRow task={task} filesAvailable={filesAvailable()} selected={watch()?.selected === task.id}
                follow={watch() && filesAvailable() && task.revision !== undefined && unique().get(task.id)
                  ? { target: followTarget(task.id), review: reviewUpdate(task.id), select: target => follow(task, target) } : undefined} />
            )}
          </For>
          <Show when={pagination()} keyed>
            {target => (
              <row gap={10} align="center" flexWrap={true}>
                <Action id="activity-prev" disabled={page() === 0} compact onClick={() => turn(target, -1)}>
                  Newer
                </Action>
                <label id="activity-page" color={theme().muted}>{page() + 1 + " / " + pages()}</label>
                <Action id="activity-next" disabled={page() + 1 === pages()} compact onClick={() => turn(target, 1)}>
                  Older
                </Action>
              </row>
            )}
          </Show>
        </Show>
      </Box>
    </column>
  );
}

function Control(props: PaneProps) {
  const info = () => props.state.workspace;
  const destination = (name: string) =>
    applications.find(item => item.id === name && canOpenApplication(props.state, item.id));
  return (
    <column gap={16} flexShrink={0}>
      <Box title="Current session">
        <label id="control-runtime" color={theme().ink}>
          {runtimeLabel(info())}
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
              <column flexGrow={1} minWidth={194} gap={4}>
                <Heading level={3}>{app.name + " · " + providerVersion(app)}</Heading>
                <Show when={runtimeIdentity(app)}>
                  {identity => (
                    <label id={"control-identity-" + app.name} fontSize={13} color={theme().muted}>
                      {identity()}
                    </label>
                  )}
                </Show>
              </column>
              <label id={"control-status-" + app.name} color={theme().muted}>
                {app.visible ? "On screen" : app.running ? "Running" : "Stopped"}
              </label>
              <Show when={destination(app.name)} keyed>
                {item => (
                  <Action id={"control-open-" + item.id} compact onClick={() => props.request(item.id)}>
                    {"Open " + item.label}
                  </Action>
                )}
              </Show>
            </row>
          )}
        </For>
      </Box>
    </column>
  );
}

export function WorkspaceSection(props: AppsProps & ActivityProps) {
  const [review, setReview] = createSignal<ReviewCapability | null>(previous => {
    const session = props.state.workspace;
    return session?.section === "apps" && session.managerAvailable && !props.installedSearch ? previous ?? null : null;
  });
  function reviewAccess(capability: ReviewCapability) {
    if (!props.state.workspace?.managerAvailable) return;
    setReview(capability);
    props.request("workspace", { section: "apps" });
  }

  // Key scroll by page so live task and permission updates keep the offset.
  return (
    <Show when={props.state.workspace?.section} keyed>
      {section => (
        <column id={"workspace-" + section} flex={1} minHeight={0} minWidth={0}
          gap={18} padding={14} overflow="scroll">
          <row align="center" justify="between" gap={8} flexShrink={0} flexWrap={true}>
            <Heading>{sections.find(s => s.id === section)?.label}</Heading>
            <Show when={section === "apps" && props.state.workspace?.managerAvailable}>
              <Show when={!props.state.workspace?.managerOpen} fallback={
                <label id="apps-manager-open" role="status" color={theme().muted}>Manager open in this workspace</label>
              }>
                <Action id="apps-manage" compact primary onClick={() => props.request("manage_apps")}>
                  Manage packages
                </Action>
              </Show>
            </Show>
          </row>
          <Show when={section === "apps"}>
            <Show when={review()} fallback={
              <Apps state={props.state} request={props.request}
                installedSearch={props.installedSearch} clearSearch={props.clearSearch} />
            }>
              {capability => (
                <AccessReview state={props.state} request={props.request} capability={capability()}
                  close={() => setReview(null)} />
              )}
            </Show>
          </Show>
          <Show when={section === "activity"}>
            <Activity state={props.state} request={props.request} activity={props.activity} />
          </Show>
          <Show when={section === "control"}><Control state={props.state} request={props.request} /></Show>
          <Show when={section === "settings"}>
            <Settings state={props.state} request={props.request} review={reviewAccess} />
          </Show>
        </column>
      )}
    </Show>
  );
}
