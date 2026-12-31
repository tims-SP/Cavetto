// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createSignal, For, Show } from "solid-js";
import { Action, applications, Heading, theme } from "./app.tsx";
import { registerMessages, t } from "./i18n.ts";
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

function phaseLabel(phase: string) {
  if (phase === "unknown") return t("Check {files}", { files: t("Files") });
  return t(phases[phase] || phase);
}

function tipLabel(status: string) {
  if (status === "saved") {
    return t("Open {files} and choose Show receipt to see the saved file and its SHA-256.", { files: t("Files") });
  }
  const tip = tips[status];
  return tip ? t(tip) : tip;
}

function warning(phase: string) {
  return ["failed", "unknown", "conflict"].includes(phase);
}

function pending(phase: string) {
  return ["waiting", "preparing", "committing", "verifying", "cancelling"].includes(phase);
}

function SaveRow(props: { task: Task; id?: string; follow?: (() => void) | undefined; selected?: boolean }) {
  const size = () => {
    const { prepared, phase, bytes } = props.task;
    if (bytes === undefined) return "";
    const progress = prepared !== undefined && pending(phase);
    return progress
      ? t("{prepared} / {bytes} bytes", { prepared, bytes })
      : t("{bytes} bytes", { bytes });
  };
  return (
    <row id={props.id} gap={8} align="center" flexWrap={true} justify="between">
      <row gap={8} align="center" minWidth={0} flexShrink={1}>
        <column width={7} height={7} radius={4} flexShrink={0}
          background={warning(props.task.phase) ? theme().warn : theme().muted} />
        <label color={warning(props.task.phase) ? theme().warn : theme().ink} fontSize={14} flexShrink={1}>
          {phaseLabel(props.task.phase)}
        </label>
      </row>
      <Show when={!props.id}>
        <label color={theme().muted} fontSize={13}>{t("Save · {id}", { id: props.task.id.slice(0, 8) })}</label>
      </Show>
      <Show when={size()}>
        <label color={theme().muted} fontSize={13}>{size()}</label>
      </Show>
      <Show when={props.follow}>
        <Action id={"activity-follow-" + props.task.id} compact disabled={!!props.selected}
          onClick={() => props.follow?.()}>
          {pending(props.task.phase) ? (props.selected ? "Following" : "Follow")
            : (props.selected ? "Selected" : "Select")}
        </Action>
      </Show>
    </row>
  );
}

export function RecentSaves(props: PaneProps) {
  const tasks = () => props.state.workspace?.tasks;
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
          <label color={theme().ink} fontSize={14}>
            {t(tasks() ? "No saves yet." : "Task history is unavailable.")}
          </label>
          <Show when={tasks()}>
            <label color={theme().muted} width="full" fontSize={13}>
              {t("Add an article from {reader} to your board, then choose Save as.", { reader: t("Reader") })}
            </label>
          </Show>
        </column>
      }>
        <For each={tasks()?.slice(0, 3)}>
          {(task, index) => <SaveRow id={"home-save-" + index()} task={task} />}
        </For>
      </Show>
      <row gap={8} flexWrap={true}>
        <Show when={tasks()?.length === 0}>
          <Action id="home-save-reader" compact onClick={() => props.request("reader")}>
            {t("Open {label}", { label: t("Reader") })}
          </Action>
        </Show>
        <Action id="home-save-files" compact onClick={() => props.request("files")}>
          {t("Open {label}", { label: t("Files") })}
        </Action>
      </row>
    </column>
  );
}

function Activity(props: PaneProps) {
  const tasks = () => props.state.workspace?.tasks;
  const latest = () => props.state.workspace?.latestSave;
  const watch = () => props.state.workspace?.activityWatch;
  const selected = () => tasks()?.find(task => task.id === watch()?.selected);
  // History has no delegation or destination. Only offer navigation.
  // Board must obtain a new Save as request, and Files owns confirmation.
  const canReview = () => {
    const task = selected();
    const rows = tasks();
    return task && rows && !watch()?.error && task.id === rows[0]?.id
      && (task.phase === "conflict" || task.phase === "failed")
      && latest()?.status === task.phase && !rows.some(row => pending(row.phase))
      && canOpenApplication(props.state, "board");
  };
  const [allPage, setAllPage] = createSignal(0);
  const [issuesPage, setIssuesPage] = createSignal(0);
  const [issues, setIssues] = createSignal(false);
  const filtered = () => (tasks() || []).filter(task => !issues() || warning(task.phase));
  const pages = () => Math.ceil(filtered().length / pageSize);
  const page = () => Math.min(issues() ? issuesPage() : allPage(), Math.max(0, pages() - 1));
  const turn = (delta: number) => {
    const next = Math.max(0, Math.min(page() + delta, pages() - 1));
    if (issues()) setIssuesPage(next);
    else setAllPage(next);
  };
  return (
    <column gap={14} minWidth={0} flexShrink={0}>
      <Box title={t("Latest result")}>
        <Show when={latest()} fallback={
          <label id="activity-result-empty" color={theme().muted}>
            {t("Open {files} to see the latest receipt or cancel a pending save.", { files: t("Files") })}
          </label>
        }>
          {result => (
            <column gap={6} minWidth={0}>
              <label id="activity-result" role="status" color={warning(result().status) ? theme().warn : theme().ink}>
                {phaseLabel(result().status)
                  + (result().bytes === undefined ? "" : " · " + t("{bytes} bytes", { bytes: result().bytes ?? 0 }))}
              </label>
              <label id="activity-tip" color={theme().muted} width="full">{tipLabel(result().status)}</label>
            </column>
          )}
        </Show>
        <row>
          <Action id="activity-open-files" onClick={() => props.request("files")}>
            {t("Open {label}", { label: t("Files") })}
          </Action>
        </row>
      </Box>
      <Box title={t("Save history")}>
        <Show when={watch()?.error}>
          <label id="activity-watch-error" color={theme().warn} role="status" width="full">
            {t("Could not follow this save. Select a task in the current list.")}
          </label>
        </Show>
        <Show when={selected()}>
          {task => (
            <label id={watch()?.updated ? "activity-watch-update" : "activity-watch-selected"}
              color={warning(task().phase) ? theme().warn : theme().ink} role="status" width="full">
              {t(watch()?.updated ? "Save updated" : pending(task().phase) ? "Following" : "Selected")
                + " · " + task().id + " · " + phaseLabel(task().phase)}
            </label>
          )}
        </Show>
        <Show when={canReview()}>
          <row gap={10} flexWrap={true} align="center">
            <Action id="activity-review-board" compact onClick={() => props.request("board")}>
              {t("Review on {board}", { board: t("Board") })}
            </Action>
            <label minWidth={180} flex={1} color={theme().muted} fontSize={13}>
              {t("To try again, choose an article, use Save as… and confirm a destination in {files}.", { files: t("Files") })}
            </label>
          </row>
        </Show>
        <Show when={tasks()?.length} fallback={
          <label id="activity-empty" color={theme().muted}>
            {t(tasks() ? "No save tasks in this profile." : "Task history is unavailable.")}
          </label>
        }>
          <row gap={8} align="center" flexWrap={true}>
            <Action id="activity-filter" compact primary={issues()} onClick={() => setIssues(!issues())}>
              {issues() ? "Show all saves" : "Show issues"}
            </Action>
            <label id="activity-count" fontSize={13} color={theme().muted}>
              {t(filtered().length === 1 ? "{count} task" : "{count} tasks", { count: filtered().length })}
            </label>
          </row>
          <Show when={!filtered().length}>
            <label id="activity-no-issues" color={theme().muted}>{t("No issues in the available history.")}</label>
          </Show>
          <For each={filtered().slice(page() * pageSize, (page() + 1) * pageSize)}>
            {task => (
              <SaveRow task={task} selected={watch()?.selected === task.id}
                follow={watch() && task.revision !== undefined
                  ? () => props.request("follow_activity_task", { id: task.id, revision: task.revision })
                  : undefined} />
            )}
          </For>
          <Show when={pages() > 1}>
            <row gap={10} align="center" flexWrap={true}>
              <Action id="activity-prev" disabled={page() === 0} compact onClick={() => turn(-1)}>
                Newer
              </Action>
              <label id="activity-page" color={theme().muted}>{t("{page} / {pages}", { page: page() + 1, pages: pages() })}</label>
              <Action id="activity-next" disabled={page() + 1 === pages()} compact onClick={() => turn(1)}>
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
  const destination = (name: string) =>
    applications.find(item => item.id === name && canOpenApplication(props.state, item.id));
  return (
    <column gap={16} flexShrink={0}>
      <Box title={t("Current session")}>
        <label id="control-runtime" color={theme().ink}>
          {runtimeLabel(info())}
        </label>
        <label id="control-availability" color={theme().muted}>
          {t(info()?.controlAvailable ? "Developer control is available." : "Developer control is unavailable.")}
        </label>
        <row align="center" gap={10} flexWrap={true}>
          <label id="control-revision" color={theme().muted}>
            {t("Scene revision {revision}", { revision: String(info()?.revision) })}
          </label>
          <Action id="control-refresh" compact onClick={() =>
            props.request("workspace", { section: "control" })}>Refresh</Action>
        </row>
      </Box>
      <Box title={t("Runtime inspector")}>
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
                {t(app.visible ? "On screen" : app.running ? "Running" : "Stopped")}
              </label>
              <Show when={destination(app.name)} keyed>
                {item => (
                  <Action id={"control-open-" + item.id} compact onClick={() => props.request(item.id)}>
                    {t("Open {label}", { label: t(item.label) })}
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

export function WorkspaceSection(props: AppsProps) {
  const [review, setReview] = createSignal<ReviewCapability | null>(previous => {
    const session = props.state.workspace;
    return session?.section === "apps" && session.managerAvailable && !props.installedSearch ? previous ?? null : null;
  });
  function reviewAccess(capability: ReviewCapability) {
    if (!props.state.workspace?.managerAvailable) return;
    setReview(capability);
    props.request("workspace", { section: "apps" });
  }

  // Rune stores scroll by the mounted node. A page change needs its own
  // scroll container. Fresh activity, permission or theme data does not.
  return (
    <Show when={props.state.workspace?.section} keyed>
      {section => (
        <column id={"workspace-" + section} flex={1} minHeight={0} minWidth={0}
          gap={18} padding={14} overflow="scroll">
          <row align="center" justify="between" gap={8} flexShrink={0} flexWrap={true}>
            <Heading>{sections.find(s => s.id === section)?.label}</Heading>
            <Show when={section === "apps" && props.state.workspace?.managerAvailable}>
              <Show when={props.state.workspace?.platform !== "android"}>
                <Show when={!props.state.workspace?.managerOpen} fallback={
                  <label id="apps-manager-open" role="status" color={theme().muted}>{t("Manager open in this workspace")}</label>
                }>
                  <Action id="apps-manage" compact primary onClick={() => props.request("manage_apps")}>
                    Manage packages
                  </Action>
                </Show>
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
          <Show when={section === "activity"}><Activity state={props.state} request={props.request} /></Show>
          <Show when={section === "control"}><Control state={props.state} request={props.request} /></Show>
          <Show when={section === "settings"}>
            <Settings state={props.state} request={props.request} review={reviewAccess} />
          </Show>
        </column>
      )}
    </Show>
  );
}

registerMessages("zh-CN", {
  "Reader": "阅读器",
  "Board": "看板",
  "Files": "文件",
  "Images": "图片",
  "Books": "图书",
  "Video": "视频",
  "Check {files}": "检查{files}",
  "Waiting for the library": "正在等待资料库",
  "Preparing": "准备中",
  "Writing": "写入中",
  "Verifying": "验证中",
  "Cancelling": "取消中",
  "Saved": "已保存",
  "Cancelled": "已取消",
  "Failed": "失败",
  "Finished": "已完成",
  "Name already in use": "名称已被使用",
  "Recovered after interruption": "中断后已恢复",
  "Open {files} and choose Show receipt to see the saved file and its SHA-256.": "打开{files}并选择“查看回执”，以查看已保存的文件及其 SHA-256。",
  "The contents were verified after an interruption. The original save was not confirmed.": "中断后已验证内容。原始保存未得到确认。",
  "The save was cancelled.": "保存已取消。",
  "The existing file is unchanged. Choose another destination to save a copy.": "现有文件未更改。请选择其他目标位置以保存副本。",
  "Check the destination before retrying. The latest save could not be verified.": "重试前请检查目标位置。最新保存无法验证。",
  "The save failed. Check access and available storage before retrying.": "保存失败。重试前请检查访问权限和可用存储空间。",
  "{prepared} / {bytes} bytes": "{prepared} / {bytes} 字节",
  "{bytes} bytes": "{bytes} 字节",
  "Save · {id}": "保存 · {id}",
  "Recent saves": "最近保存",
  "View activity": "查看活动",
  "No saves yet.": "还没有保存。",
  "Task history is unavailable.": "任务历史不可用。",
  "Add an article from {reader} to your board, then choose Save as.": "从{reader}向你的看板添加文章，然后选择“另存为”。",
  "Open {label}": "打开{label}",
  "Latest result": "最新结果",
  "Open {files} to see the latest receipt or cancel a pending save.": "打开{files}查看最新回执或取消待处理的保存。",
  "Save history": "保存历史",
  "Could not follow this save. Select a task in the current list.": "无法跟踪此保存。请从当前列表中选择一个任务。",
  "Save updated": "保存已更新",
  "Following": "跟踪中",
  "Selected": "已选择",
  "Follow": "跟踪",
  "Select": "选择",
  "Review on {board}": "在{board}上查看",
  "To try again, choose an article, use Save as… and confirm a destination in {files}.": "要重试，请选择一篇文章，使用“另存为…”并在{files}中确认目标位置。",
  "No save tasks in this profile.": "此配置中没有保存任务。",
  "Show all saves": "显示所有保存",
  "Show issues": "显示问题",
  "{count} task": "{count} 个任务",
  "{count} tasks": "{count} 个任务",
  "No issues in the available history.": "可用历史中没有问题。",
  "Newer": "较新",
  "Older": "较早",
  "{page} / {pages}": "{page} / {pages}",
  "Current session": "当前会话",
  "Developer control is available.": "开发者控制可用。",
  "Developer control is unavailable.": "开发者控制不可用。",
  "Scene revision {revision}": "场景版本 {revision}",
  "Refresh": "刷新",
  "Runtime inspector": "运行时检查器",
  "On screen": "显示中",
  "Running": "运行中",
  "Stopped": "已停止",
  "Manager open in this workspace": "包管理器已在此工作区打开",
  "Manage packages": "管理包",
});
