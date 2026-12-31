// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createSignal, For, Show, untrack } from "solid-js";
import { Action, applications, Heading, theme } from "./app.tsx";
import { registerMessages, t } from "./i18n.ts";
import {
  Box, canOpenApplication, providerVersion, runningSummary, runtimeLabel, type InstalledAccessState, type PaneProps, type ShellState,
} from "./workspace-ui.tsx";

const layouts = [["columns", "Tabs"], ["rows", "Sidebar"], ["deck", "Split deck"]] as const;
const sections = [
  { id: "privacy", title: "Privacy & security" },
  { id: "runtime", title: "Runtime & resources" },
  { id: "services", title: "Services & connections" },
  { id: "about", title: "About & recovery" },
] as const;

function appStatus(state: ShellState, id: string) {
  // A VM can still be running when the provider could not load its library.
  if (state.unavailable?.includes(id)) return t("Not installed");
  if (state.disabled?.includes(id)) return t("Disabled");
  if (state.failed?.includes(id)) return t("Could not load");
  const app = state.workspace?.apps.find(item => item.name === id);
  if (!app) return t("Status unavailable");
  if (!app.running) return t("Stopped");
  return app.visible ? t("In layout") : t("Running");
}

function RuntimeApps(props: PaneProps) {
  return (
    <column gap={8} minWidth={0}>
      <Heading level={3}>Built-in apps</Heading>
      <For each={applications}>
        {item => (
          <row justify="between" align="center" flexWrap={true} gap={6}>
            <label id={"settings-status-" + item.id} fontSize={14}
              color={props.state.failed?.includes(item.id) ? theme().warn : theme().ink}>
              {t("{label} · {status}", { label: t(item.label), status: appStatus(props.state, item.id) })}
            </label>
            <Show when={canOpenApplication(props.state, item.id)}>
              <Action id={"settings-run-" + item.id} compact onClick={() => props.request(item.id)}>
                {t("Open {label}", { label: t(item.label) })}
              </Action>
            </Show>
          </row>
        )}
      </For>
      <row>
        <Action id="settings-runtime-apps" compact onClick={() =>
          props.request("workspace", { section: "apps" })}>Review apps</Action>
      </row>
    </column>
  );
}

export type ReviewCapability = "storage.app" | "file.picker";
type SettingsProps = PaneProps & { review: (capability: ReviewCapability) => void };

function policyLabel(state: InstalledAccessState, storage: boolean) {
  switch (state) {
    case "checking": return t("Checking access…");
    case "granted": return storage ? t("Storage allowed") : t("Feed requests allowed");
    case "denied": return t("Access blocked");
    case "revoked": return t("Access revoked");
    case "unsupported": return t("Unsupported on this platform");
    case "not_requested": return storage ? t("Not requested yet") : t("Choose a feed each time");
    case "prompt_required": return t("Approval required");
    default: return t("Could not verify access. Close the app and try again.");
  }
}

// Only the trusted host can change access. Preserve the host's original
// catalog index when filtering, so the gesture identifies the exact live row.
export function AccessReview(props: PaneProps & { capability: ReviewCapability; close: () => void }) {
  const session = () => props.state.workspace;
  const matches = () => session()?.installed.flatMap((app, index) => {
    if (!app.publisher || !app.digest || !app.capabilities?.includes(props.capability)) return [];
    const state = app.access?.capability === props.capability ? app.access.state : undefined;
    return [{ app, index, state }];
  }) ?? [];
  const storage = () => props.capability === "storage.app";
  const incomplete = () => session()?.catalogIncomplete
    || session()?.installed.some(app => !app.publisher || !app.digest || !app.capabilities);
  const checking = () => matches().some(row => row.state === "checking");
  // Remember only the release the user checked. Access always comes from the live row.
  type Installed = NonNullable<ReturnType<typeof session>>["installed"][number];
  const [checked, setChecked] = createSignal<Pick<Installed, "id" | "version" | "publisher" | "digest">>();
  function check({ id, version, publisher, digest }: Installed) {
    if (!publisher || !digest) return;
    setChecked({ id, version, publisher, digest });
    props.request("review_installed_access", { id, capability: props.capability });
  }
  const changed = () => {
    const previous = checked();
    if (!previous || session()?.managerOpen || incomplete()) return false;
    return !matches().some(({ app }) => app.id === previous.id && app.version === previous.version
      && app.publisher === previous.publisher && app.digest === previous.digest);
  };
  return (
    <Box title={t(storage() ? "Private storage" : "Feed requests")}>
      <column id="access-declarations" minWidth={0} gap={10}>
        <label width="full" color={theme().ink}>
          {t(storage() ? "Blocking storage keeps the app’s private data."
            : "Allowing requests still requires you to choose a feed each time.")}
        </label>
        <label id="access-manager-state" role="status" width="full" color={theme().muted}>
          {t(session()?.platform === "web"
            ? storage()
              ? "Match the app ID and version. Choose Check access or Refresh access on that row to block or restore private storage."
              : "Feed requests for installed apps are unavailable on the web."
            : (session()?.managerOpen
              ? "In the open manager, match the app ID and version. Choose Manage → {capability} to check current access, block it or restore it."
              : "Choose Manage packages, then match the app ID and version. Choose Manage → {capability} to check current access, block it or restore it."),
            { capability: t(storage() ? "Storage access" : "Feed requests") })}
        </label>
        <Heading level={3}>Apps that requested access</Heading>
        <Show when={incomplete()}>
          <label id="access-incomplete" role="alert" color={theme().warn}>{t("Some packages could not be verified.")}</label>
        </Show>
        <Show when={!session()?.catalogLoading} fallback={<label color={theme().muted}>{t("Checking installed apps…")}</label>}>
          <Show when={changed()}>
            <label id="access-changed" role="alert" width="full" color={theme().warn}>
              {t("The app changed or was removed. Check access again if it’s listed.")}
            </label>
          </Show>
          <Show when={!matches().length && !incomplete()}>
            <label id="access-empty" color={theme().muted}>{t("No installed apps requested this access.")}</label>
          </Show>
          <For each={matches()}>
            {({ app, index, state }) => (
              <column gap={4} minWidth={0} padding={10} radius={10} background={theme().group}>
                <Heading level={3}>{app.label}</Heading>
                <label width="full" color={theme().ink}>{app.id + " · v" + app.version}</label>
                <label width="full" color={theme().muted}>{t("Declared · {capability}", { capability: props.capability })}</label>
                <Show when={app.running || !app.enabled || session()?.managerOpen} fallback={
                  <column gap={4}>
                    <Show when={state}>
                      {value => <label width="full" role="status" color={theme().ink}>
                        {policyLabel(value(), storage())}
                      </label>}
                    </Show>
                    <row gap={8} flexWrap={true}>
                      <Action id={"access-" + (storage() ? "storage-" : "feed-") + index} compact
                        disabled={checking()} onClick={() => check(app)}>
                        {state ? "Refresh access" : "Check access"}
                      </Action>
                      <Show when={state && state !== "checking" && state !== "unsupported"}>
                        <Action id={"access-apply-" + (storage() ? "storage-" : "feed-") + index} compact
                          disabled={checking()} onClick={() => props.request("apply_installed_access", {
                            id: app.id, capability: props.capability,
                            allow: state === "denied" || state === "revoked" })}>
                          {state === "denied" || state === "revoked" ? "Restore access" : "Block access"}
                        </Action>
                      </Show>
                    </row>
                  </column>
                }>
                  <label width="full" role="status" color={theme().warn}>
                    {t(app.running ? "Close the app before reviewing access."
                      : !app.enabled ? "App disabled." : "Check again when the manager closes.")}
                  </label>
                </Show>
              </column>
            )}
          </For>
        </Show>
        <row>
          <Action id="access-all" compact onClick={props.close}>Show all apps</Action>
        </row>
      </column>
    </Box>
  );
}

function MoreSettings(props: SettingsProps) {
  const [section, setSection] = createSignal<(typeof sections)[number]>();
  const session = () => props.state.workspace;
  const shell = () => session()?.apps.find(app => app.name === "shell" || app.name === "shell-deck");
  const go = (section: "apps" | "control" | "activity") => props.request("workspace", { section });
  return (
    <Box title={t(section()?.title || "This workspace")}>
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
                {t("An app can declare a capability without receiving permission. Review its details in Apps.")}
              </label>
              <Show when={session()?.managerAvailable}>
                <Heading level={3}>Installed app requests</Heading>
                <row gap={8} flexWrap={true}>
                  <Action id="settings-private-storage" onClick={() => props.review("storage.app")}>Private storage</Action>
                  <Action id="settings-feed-requests" onClick={() => props.review("file.picker")}>Feed requests</Action>
                </row>
              </Show>
              <label color={theme().muted} width="full">
                {t("On desktop, use App connections to review sharing between {reader}, {board} and {files}.", {
                  reader: t("Reader"), board: t("Board"), files: t("Files"),
                })}
              </label>
              <row>
                <Action id="settings-privacy-apps" onClick={() => go("apps")}>Review apps</Action>
              </row>
            </Show>
            <Show when={entry().id === "runtime"}>
              <label color={theme().ink} width="full">{runtimeLabel(session())}</label>
              <row align="center" flexWrap={true} gap={8}>
                <label id="settings-runtime-revision" color={theme().muted}>
                  {t("Scene revision {revision}", { revision: String(session()?.revision) })}
                </label>
                <Action id="settings-runtime-refresh" compact onClick={() =>
                  props.request("workspace", { section: "settings" })}>Refresh</Action>
              </row>
              <Show when={session()?.apps.length}>
                <row align="center" flexWrap={true} gap={8}>
                  <label color={theme().muted}>{t("Session total")}</label>
                  <label color={theme().ink}>{runningSummary(session()?.apps ?? [])}</label>
                </row>
              </Show>
              <row gap={8} flexWrap={true}>
                <Action id="settings-runtime-control" onClick={() => go("control")}>Inspect runtime</Action>
                <Show when={canOpenApplication(props.state, "files")}>
                  <Action id="settings-runtime-files" onClick={() => props.request("files")}>Check storage</Action>
                </Show>
              </row>
              <RuntimeApps state={props.state} request={props.request} />
            </Show>
            <Show when={entry().id === "services"}>
              <label id="settings-control-status" width="full" color={theme().ink}>
                {t(session()?.controlAvailable ? "Developer control is available." : "Developer control is unavailable.")}
              </label>
              <label id="settings-manager-status" width="full" color={theme().ink}>
                {t(!session()?.managerAvailable ? "Package manager unavailable."
                  : session()?.managerOpen ? "Package manager open." : "Package manager available.")}
              </label>
              <row flexWrap={true} gap={8}>
                <Action id="settings-services-control" onClick={() => go("control")}>View session</Action>
                <Show when={session()?.managerAvailable}>
                  <Action id="settings-services-apps" onClick={() => go("apps")}>View apps</Action>
                </Show>
              </row>
            </Show>
            <Show when={entry().id === "about"}>
              <label id="settings-platform" width="full" color={theme().ink}>
                {t("Cavetto · {runtime}", { runtime: runtimeLabel(session()) })}
              </label>
              <Show when={shell()}>
                {app => <label color={theme().muted}>{t("Shell · {version}", { version: providerVersion(app()) })}</label>}
              </Show>
              <label color={theme().muted} width="full">
                {t("After an interruption, review the latest save before trying again. Check Apps for unavailable releases.")}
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

export function Settings(props: SettingsProps) {
  const active = () => props.state.workspace?.theme || "dark";
  const activeLocale = () => props.state.workspace?.locale || "en";
  const [portDraft, setPortDraft] = createSignal(untrack(() => String(props.state.workspace?.controlPort ?? 8686)));
  return (
    <row width="full" minWidth={0} flexWrap={true} gap={14} align="start" flexShrink={0}>
      <column width={340} minWidth={224} flexGrow={1} flexShrink={1} gap={14}>
        <Box title={t("Appearance")}>
          <label id="appearance-summary" color={theme().muted}>
            {t(active() === "light" ? "Light theme" : "Dark theme")}
          </label>
          <row gap={6} flexWrap={true}>
            <Action id="theme-dark" primary={active() === "dark"}
              onClick={() => props.request("appearance", { theme: "dark" })}>Dark</Action>
            <Action id="theme-light" primary={active() === "light"}
              onClick={() => props.request("appearance", { theme: "light" })}>Light</Action>
          </row>
          <label color={theme().muted}>{t("Language")}</label>
          <row gap={6} flexWrap={true}>
            <Action id="locale-en" primary={activeLocale() === "en"}
              onClick={() => props.request("locale", { locale: "en" })}>English</Action>
            <Action id="locale-zh-CN" primary={activeLocale() === "zh-CN"}
              onClick={() => props.request("locale", { locale: "zh-CN" })}>中文（简体）</Action>
          </row>
          <label color={theme().muted}>{t("Developer control port")}</label>
          <row gap={6} flexWrap={true} align="center">
            <input id="control-port" role="textbox" name={t("Developer control port")}
              placeholder="8686" value={portDraft()} color={theme().ink} background={theme().group}
              onInput={(ev: { value?: string; text?: string }) => setPortDraft(ev.value ?? ev.text ?? "")} />
            <Action id="control-port-apply" compact
              onClick={() => props.request("control_port", { port: Number(portDraft()) })}>Apply</Action>
          </row>
          <label color={theme().muted} fontSize={13}>{t("Takes effect after restart.")}</label>
          <Show when={props.state.workspace?.prefsError}>
            <label id="appearance-error" color={theme().bad}>{t("Cannot save appearance. Check profile access.")}</label>
          </Show>
        </Box>
        <Box title={t("General")}>
          <label color={theme().muted}>{t("App layout")}</label>
          <row gap={6} flexWrap={true}>
            <For each={layouts}>
              {choice => (
                <Action id={"settings-" + choice[0]} primary={props.state.skin === choice[0]}
                  onClick={() => props.request("switch_skin", { skin: choice[0] })}>{t(choice[1])}</Action>
              )}
            </For>
          </row>
        </Box>
      </column>
      <column width={366} minWidth={224} flexGrow={1} flexShrink={1} gap={14}>
        <Box title={t("Storage & data")}>
          <label width="full" fontSize={13} color={theme().muted}>{t("Browse Cavetto Home and check file and app storage.")}</label>
          <row flexWrap={true} gap={8}>
            <Action id="settings-files" onClick={() => props.request("files")}>
              {t("Open {label}", { label: t("Files") })}
            </Action>
            <Action id="settings-history" onClick={() => props.request("workspace", { section: "activity" })}>
              Save history
            </Action>
          </row>
        </Box>
        <MoreSettings state={props.state} request={props.request} review={props.review} />
      </column>
    </row>
  );
}

registerMessages("zh-CN", {
  "Reader": "阅读器",
  "Board": "看板",
  "Files": "文件",
  "Images": "图片",
  "Books": "图书",
  "Video": "视频",
  "Tabs": "标签页",
  "Sidebar": "侧边栏",
  "Split deck": "分屏",
  "Privacy & security": "隐私与安全",
  "Runtime & resources": "运行时与资源",
  "Services & connections": "服务与连接",
  "About & recovery": "关于与恢复",
  "Not installed": "未安装",
  "Disabled": "已禁用",
  "Could not load": "无法加载",
  "Status unavailable": "状态不可用",
  "Stopped": "已停止",
  "In layout": "在布局中",
  "Running": "运行中",
  "Built-in apps": "内置应用",
  "{label} · {status}": "{label} · {status}",
  "Open {label}": "打开{label}",
  "Review apps": "查看应用",
  "Checking access…": "正在检查访问权限…",
  "Storage allowed": "已允许存储",
  "Feed requests allowed": "已允许订阅源请求",
  "Access blocked": "访问已阻止",
  "Access revoked": "访问已撤销",
  "Unsupported on this platform": "此平台不支持",
  "Not requested yet": "尚未请求",
  "Choose a feed each time": "每次选择订阅源",
  "Approval required": "需要批准",
  "Could not verify access. Close the app and try again.": "无法验证访问权限。请关闭应用后重试。",
  "Private storage": "私有存储",
  "Feed requests": "订阅源请求",
  "Blocking storage keeps the app’s private data.": "阻止存储会保留应用的私有数据。",
  "Allowing requests still requires you to choose a feed each time.": "允许请求仍需要你每次选择订阅源。",
  "Match the app ID and version. Choose Check access or Refresh access on that row to block or restore private storage.": "匹配应用 ID 和版本。在该行选择“检查访问”或“刷新访问”以阻止或恢复私有存储。",
  "Feed requests for installed apps are unavailable on the web.": "网页端不支持已安装应用的订阅源请求。",
  "In the open manager, match the app ID and version. Choose Manage → {capability} to check current access, block it or restore it.": "在已打开的包管理器中，匹配应用 ID 和版本。选择“管理”→“{capability}”以检查当前访问权限、阻止或恢复它。",
  "Choose Manage packages, then match the app ID and version. Choose Manage → {capability} to check current access, block it or restore it.": "选择“管理包”，然后匹配应用 ID 和版本。选择“管理”→“{capability}”以检查当前访问权限、阻止或恢复它。",
  "Storage access": "存储访问",
  "Apps that requested access": "请求访问权限的应用",
  "Some packages could not be verified.": "部分包无法验证。",
  "Checking installed apps…": "正在检查已安装的应用…",
  "The app changed or was removed. Check access again if it’s listed.": "应用已更改或被移除。如果它仍在列表中，请再次检查访问权限。",
  "No installed apps requested this access.": "没有已安装的应用请求此访问权限。",
  "Declared · {capability}": "已声明 · {capability}",
  "Refresh access": "刷新访问",
  "Check access": "检查访问",
  "Close the app before reviewing access.": "请在查看访问权限前关闭应用。",
  "App disabled.": "应用已禁用。",
  "Check again when the manager closes.": "请在包管理器关闭后再次检查。",
  "Show all apps": "显示所有应用",
  "This workspace": "此工作区",
  "Back to settings": "返回设置",
  "An app can declare a capability without receiving permission. Review its details in Apps.": "应用可以声明能力而不获得权限。请在“应用”中查看其详情。",
  "Installed app requests": "已安装应用的请求",
  "On desktop, use App connections to review sharing between {reader}, {board} and {files}.": "在桌面端，使用“应用连接”查看{reader}、{board}和{files}之间的共享。",
  "Scene revision {revision}": "场景版本 {revision}",
  "Refresh": "刷新",
  "Session total": "会话总计",
  "Inspect runtime": "检查运行时",
  "Check storage": "检查存储",
  "Developer control is available.": "开发者控制可用。",
  "Developer control is unavailable.": "开发者控制不可用。",
  "Package manager unavailable.": "包管理器不可用。",
  "Package manager open.": "包管理器已打开。",
  "Package manager available.": "包管理器可用。",
  "View session": "查看会话",
  "View apps": "查看应用",
  "Cavetto · {runtime}": "Cavetto · {runtime}",
  "Shell · {version}": "Shell · {version}",
  "After an interruption, review the latest save before trying again. Check Apps for unavailable releases.": "中断后，请在重试前查看最新的保存记录。请在“应用”中检查不可用的版本。",
  "Review saves": "查看保存记录",
  "Check apps": "检查应用",
  "Appearance": "外观",
  "Dark": "深色",
  "Light": "浅色",
  "Light theme": "浅色主题",
  "Dark theme": "深色主题",
  "Language": "语言",
  "Developer control port": "开发者控制端口",
  "Takes effect after restart.": "重启应用后生效。",
  "Apply": "应用",
  "Block access": "阻止访问",
  "Restore access": "恢复访问",
  "English": "English",
  "中文（简体）": "中文（简体）",
  "Cannot save appearance. Check profile access.": "无法保存外观设置。请检查配置文件访问权限。",
  "General": "通用",
  "App layout": "应用布局",
  "Storage & data": "存储与数据",
  "Browse Cavetto Home and check file and app storage.": "浏览 Cavetto Home 并检查文件和应用存储。",
  "Save history": "保存历史",
});
