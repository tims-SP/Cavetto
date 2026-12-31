// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createMemo, createSignal, For, Show, untrack } from "solid-js";
import { Input } from "../../packages/ui-kit/solid/index.js";
import { Action, applications, DestinationAction, Heading, searchKey, theme } from "./app.tsx";
import { registerMessages, t } from "./i18n.ts";
import { Box, providerVersion, runtimeIdentity, type Connection, type PaneProps } from "./workspace-ui.tsx";

export interface AppsProps extends PaneProps {
  installedSearch: { term: string } | null;
  clearSearch: () => void;
}

type Installed = NonNullable<PaneProps["state"]["workspace"]>["installed"][number];

function sameRelease(selected: Installed, current: Installed) {
  return selected.id === current.id && selected.version === current.version
    && selected.publisher === current.publisher && selected.digest === current.digest;
}

function LocalPackages(props: PaneProps) {
  const imports = () => props.state.workspace?.packageImports ?? [];
  const review = () => props.state.workspace?.packageReview;
  const releases = () => props.state.workspace?.sourceReleases ?? [];
  const [sourceInput, setSourceInput] = createSignal(untrack(() => ""));
  return (
    <Show when={props.state.workspace?.managerAvailable}>
      <Box title={t("Local packages")}>
        <label color={theme().muted} fontSize={13}>
          {t("Put a signed .cavetto package and its publisher .pub key with the same name in the app's imports folder.")}
        </label>
        <Show when={imports().length} fallback={<label color={theme().muted}>{t("No packages waiting for import.")}</label>}>
          <For each={imports()}>
            {(name, index) => (
              <row justify="between" align="center" flexWrap={true} gap={8}>
                <label color={theme().ink} fontSize={14}>{name}</label>
                <Action id={"packages-review-" + index()} compact
                  onClick={() => props.request("review_package", { name })}>Review</Action>
              </row>
            )}
          </For>
        </Show>
        <label color={theme().muted} fontSize={13}>{t("External source: GitHub/Gitee repository URL or npm package name")}</label>
        <row gap={8} flexWrap={true} align="center">
          <input id="packages-source" role="textbox" name={t("External source")}
            placeholder="https://github.com/owner/repo" value={sourceInput()}
            color={theme().ink} background={theme().group}
            onInput={(ev: { value?: string; text?: string }) => setSourceInput(ev.value ?? ev.text ?? "")} />
          <Action id="packages-source-browse" compact onClick={() =>
            props.request("load_source", { input: sourceInput() })}>Browse</Action>
        </row>
        <Show when={releases().length}>
          <label color={theme().muted} fontSize={13}>{t("Releases")}</label>
          <For each={releases()}>
            {(item, index) => (
              <row justify="between" align="center" flexWrap={true} gap={8}>
                <column minWidth={0} flexGrow={1}>
                  <label color={theme().ink} fontSize={14}>{item.name || item.tag}</label>
                  <label color={theme().muted} fontSize={12}>{item.tag + " · " + item.assets.join(", ")}</label>
                </column>
                <Action id={"packages-release-" + index()} compact
                  onClick={() => props.request("fetch_release", { release: index() })}>Get</Action>
              </row>
            )}
          </For>
        </Show>
        <Show when={review()} keyed>
          {item => (
            <column gap={6} minWidth={0} padding={10} radius={10} background={theme().group}>
              <label color={theme().ink} fontSize={14}>{item.label + " · v" + item.version}</label>
              <label color={theme().muted} fontSize={13}>{item.id}</label>
              <label color={theme().muted} fontSize={13}>{t("Publisher key · SHA-256")}: {item.publisher}</label>
              <label color={theme().muted} fontSize={13}>{t("Capabilities")}: {item.capabilities.join(", ") || t("None")}</label>
              <Show when={item.previousVersion !== undefined && item.previousVersion !== null}>
                <label color={theme().muted} fontSize={13}>{t("Updates version {version}", { version: item.previousVersion ?? 0 })}</label>
              </Show>
              <row gap={8} flexWrap={true}>
                <Action id="packages-confirm" compact primary
                  onClick={() => props.request("confirm_package", { name: item.name })}>Install</Action>
                <Action id="packages-cancel" compact
                  onClick={() => props.request("cancel_package")}>Cancel</Action>
              </row>
            </column>
          )}
        </Show>
      </Box>
    </Show>
  );
}

function InstalledApps(props: PaneProps & { initialQuery?: string }) {
  const [query, setQuery] = createSignal(untrack(() => props.initialQuery ?? ""));
  // Keep the inspected release while the native manager changes the live catalog.
  // Running and enabled are properties of the installation, not the signed package.
  const [details, setDetails] = createSignal<{ app: Installed; focused: boolean }>();
  const focused = () => details()?.focused ? details()?.app : undefined;
  const installed = () => props.state.workspace?.installed ?? [];
  const matching = createMemo(() => {
    const term = searchKey(query().trim());
    // Preserve catalog positions. Launch gestures are tied to these IDs by Host.
    return installed().map((_, index) => index).filter(index => {
      const app = installed()[index];
      if (focused()) return app?.id === focused()?.id;
      return app && (searchKey(app.label + " " + app.id).includes(term)
        || app.capabilities?.some(id => searchKey(id).includes(term)));
    });
  });
  return (
    <Box title={t("Installed apps")}>
      <Show when={!props.state.workspace?.managerAvailable}>
        <label id="apps-manager-unavailable" color={theme().muted}>
          {t("Package management is unavailable in this session.")}
        </label>
      </Show>
      <Show when={props.state.workspace?.catalogLoading}>
        <label id="apps-loading" role="status" color={theme().muted}>{t("Checking installed apps…")}</label>
      </Show>
      <Show when={props.state.workspace?.catalogIncomplete}>
        <label id="apps-incomplete" role="alert" width="full" color={theme().warn}>
          {t("Some apps could not be read or verified. Check access to your profile and reopen Apps. Only verified entries are shown.")}
        </label>
      </Show>
      <Show when={!installed().length && !props.state.workspace?.catalogLoading
        && !props.state.workspace?.catalogIncomplete}>
        <label id="apps-empty" width="full" color={theme().muted}>
          {t(props.state.workspace?.managerAvailable
            ? "No additional apps installed."
            : "Open the Cavetto desktop app to check installed packages.")}
        </label>
      </Show>
      <Show when={focused()}>
        {selection => (
          <column minWidth={0} gap={6}>
            <row>
              <Action id="apps-back" compact onClick={() => setDetails(undefined)}>Back to results</Action>
            </row>
            <label id="apps-focus" width="full" color={theme().ink} fontSize={14}>
              {t("Selected · {id} · v{version}", { id: selection().id, version: selection().version })}
            </label>
            <Show when={!matching().length && !props.state.workspace?.catalogLoading}>
              <label id="apps-missing" role="status" color={theme().warn}>
                {t("This app is no longer in the verified list.")}
              </label>
            </Show>
            <Show when={matching().length && props.state.workspace?.managerAvailable}>
              <label id="apps-manager-help" width="full" color={theme().muted} fontSize={13}>
                {t(props.state.workspace?.managerOpen
                  ? "Select this ID in the package manager. Return here to check the result."
                  : "Choose Manage packages and select this ID to change the installation.")}
              </label>
            </Show>
          </column>
        )}
      </Show>
      <Show when={installed().length}>
        <Show when={!focused()}>
          <Input id="apps-search" theme={theme().name} name={t("Find installed apps")}
            placeholder={t("Find by name, app ID or capability")}
            value={query()} onInput={value => setQuery(value)} />
        </Show>
        <Show when={!focused() && !matching().length}>
          <label id="apps-no-match" color={theme().muted}>{t("No matching apps.")}</label>
        </Show>
        <For each={matching()}>
          {(index: number) => {
            const app = () => installed()[index];
            const expanded = () => {
              const current = app();
              const selected = details()?.app;
              return !!(current && selected && sameRelease(selected, current));
            };
            const changed = () => !!focused() && !expanded();
            function inspect(focus: boolean) {
              const current = app();
              if (current) setDetails({ app: current, focused: focus });
            }
            const canLaunch = () => !changed() && !props.state.workspace?.catalogLoading && !app()?.running
              && app()?.enabled && !!app()?.publisher && !!app()?.digest;
            return (
              <column minWidth={0} gap={8}>
                <row gap={8} align="center" flexWrap={true}>
                  <column flexGrow={1} flexShrink={1} width={225} minWidth={0} gap={4}>
                    <Heading level={3}>{app()?.label}</Heading>
                    <label color={theme().muted} fontSize={13}>{app()?.id + " · v" + app()?.version}</label>
                  </column>
                  <Show when={!focused() || changed()}>
                    <Action id={"apps-info-" + index} compact onClick={() =>
                      expanded() ? setDetails(undefined) : inspect(!!focused())}>
                      {changed() ? "Review changes" : expanded() ? "Close" : "Details"}
                    </Action>
                  </Show>
                  <Show when={canLaunch()} fallback={
                    <label id={"apps-status-" + index} role="status" color={app()?.running ? theme().ink : theme().warn}>
                      {t(app()?.running ? "Running in this workspace"
                        : props.state.workspace?.catalogLoading ? "Checking"
                        : changed() ? "Package changed"
                        : !app()?.enabled ? "Disabled" : !app()?.publisher ? "Publisher unverified" : "Package unverified")}
                    </label>
                  }>
                    <Action id={"apps-launch-" + index} compact primary onClick={() =>
                      props.request("launch_installed", { id: app()?.id })}>Open</Action>
                  </Show>
                </row>
                <Show when={expanded()}>
                  <column id={"apps-details-" + index} minWidth={0} gap={8} padding={12} radius={10}
                    background={theme().group}>
                    <Show when={!focused() && props.state.workspace?.managerAvailable && app()?.publisher && app()?.digest}>
                      <row>
                        <Action id={"apps-focus-" + index} compact onClick={() => inspect(true)}>Focus on this app</Action>
                      </row>
                    </Show>
                    <Show when={props.state.workspace?.managerAvailable && app()?.publisher && app()?.digest}>
                      <row gap={8} flexWrap={true}>
                        <Action id={"apps-enabled-" + index} compact
                          onClick={() => props.request("set_app_enabled", {
                            id: app()?.id, enabled: !app()?.enabled })}>
                          {app()?.enabled ? "Disable" : "Enable"}
                        </Action>
                        <Action id={"apps-uninstall-" + index} compact danger
                          onClick={() => props.request("uninstall_app", {
                            id: app()?.id, delete_data: false })}>Uninstall</Action>
                        <Action id={"apps-rollback-" + index} compact
                          onClick={() => props.request("rollback_app", {
                            id: app()?.id })}>Restore previous version</Action>
                      </row>
                    </Show>
                    <Heading level={3}>Declared capabilities</Heading>
                    <label id={"apps-capabilities-" + index} fontSize={13} color={theme().ink}>
                      {app()?.capabilities?.join(", ") || t(app()?.capabilities ? "None" : "No manifest available.")}
                    </label>
                    <Show when={app()?.capabilities?.includes("storage.app")}>
                      <label id={"apps-storage-access-" + index} width="full" fontSize={13} color={theme().muted}>
                        {t("Unless denied, this app can use its private storage on launch, including retained data. This does not include Home files.")}
                      </label>
                    </Show>
                    <Show when={app()?.capabilities?.includes("file.picker")}>
                      <label id={"apps-picker-access-" + index} width="full" fontSize={13} color={theme().muted}>
                        {t("This app can ask you to select one RSS or Atom file (up to 2 MiB) in the system dialog. You choose each time. The app receives the text without the file name or path.")}
                      </label>
                    </Show>
                    <Show when={app()?.capabilities?.some(cap => cap !== "storage.app" && cap !== "file.picker")}>
                      <label width="full" fontSize={13} color={theme().muted}>
                        {t("Capabilities that need your permission still require approval.")}
                      </label>
                    </Show>
                    <label color={theme().muted} fontSize={13}>{t("Publisher key · SHA-256")}</label>
                    <label id={"apps-publisher-" + index} width="full" color={theme().ink} fontSize={13}>
                      {app()?.publisher?.match(/.{1,16}/g)?.join(" ") || t("No verified publisher on record.")}
                    </label>
                    <label color={theme().muted} fontSize={13}>{t("Signed package · SHA-256")}</label>
                    <label id={"apps-digest-" + index} width="full" color={theme().ink} fontSize={13}>
                      {app()?.digest?.match(/.{1,16}/g)?.join(" ") || t("No verified package on record.")}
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

type BuiltIn = (typeof applications)[number];

function related(link: Connection, id: BuiltIn["id"]) {
  return id === "board" || (id === "reader" && link.capability === "collect")
    || (id === "files" && link.capability === "save");
}

function Connections(props: PaneProps & { app?: BuiltIn }) {
  const access = () => props.state.workspace?.access;
  return (
    <Box title={props.app ? t("{label} connections", { label: t(props.app.label) }) : t("App connections")}>
      <Show when={access()?.unreadable}>
        <label id="provider-access-error" role="alert" color={theme().bad}>
          {t("Connections are paused. Check profile access before reopening Cavetto.")}
        </label>
      </Show>
      <For each={access()?.links.filter(link => !props.app || related(link, props.app.id)) ?? []}>
        {(link: Connection) => {
          const collect = link.capability === "collect";
          const prefix = "provider-" + link.capability + "-";
          const ask = (change: "allow" | "confirm" | "revoke") =>
            props.request("provider_access", { capability: link.capability, change });
          return (
            <column minWidth={0} gap={8}>
              <row gap={8} align="center" flexWrap={true}>
                <column width={300} minWidth={0} flexGrow={1} flexShrink={1} gap={4}>
                  <Heading level={3}>
                    {collect
                      ? t("{reader} to {board}", { reader: t("Reader"), board: t("Board") })
                      : t("{board} to {files}", { board: t("Board"), files: t("Files") })}
                  </Heading>
                  <label color={theme().muted} fontSize={13}>
                    {link.caller + " → " + link.provider + " · " + link.capability + " v" + link.version}
                  </label>
                </column>
                <label id={prefix + "status"} color={theme().ink} fontSize={13}>
                  {t(link.allowed ? "Allowed" : "Not allowed")}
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
                      ? t("Allow {board} to read the articles you add from {reader}, including their titles and text?", {
                        board: t("Board"), reader: t("Reader"),
                      })
                      : t("Allow {files} to receive the selected article from {board} after you choose a save location?", {
                        files: t("Files"), board: t("Board"),
                      })}
                  </label>
                  <label color={theme().muted} fontSize={13}>
                    {t("Access applies to these installed versions. Revoking it does not delete existing files.")}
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
          {t("Changing access requires a trusted desktop session.")}
        </label>
      </Show>
    </Box>
  );
}

function BuiltInApps(props: PaneProps & { review: (app: BuiltIn) => void }) {
  const [expanded, setExpanded] = createSignal("");
  const mounted = (id: string) => props.state.workspace?.apps.find(app => app.name === id);
  return (
    <row flexWrap={true} minWidth={0} width="full" align="start" gap={14} flexShrink={0}>
      <column width={290} minWidth={230} flexGrow={1} flexShrink={1}>
        <Box title={t("Built in")}>
          <For each={applications}>
            {item => (
              <column gap={8} minWidth={0}>
                <row justify="between" align="center" gap={8} flexWrap={true}>
                  <DestinationAction name={item.id} label={item.label} state={props.state} request={props.request} />
                  <label color={theme().muted} fontSize={13}>
                    {providerVersion(mounted(item.id))}
                  </label>
                  <Show when={mounted(item.id)}>
                    <Action id={"builtin-info-" + item.id} quiet compact onClick={() =>
                      setExpanded(expanded() === item.id ? "" : item.id)}>
                      {expanded() === item.id ? "Close" : "Details"}
                    </Action>
                  </Show>
                </row>
                <Show when={expanded() === item.id && mounted(item.id)}>
                  {app => (
                    <column id={"builtin-details-" + item.id} gap={6} padding={10} radius={10} background={theme().group}>
                      <Heading level={3}>{item.label}</Heading>
                      <label color={theme().ink}>{t(app().running ? "Running" : "Stopped")}</label>
                      <Show when={runtimeIdentity(app())}>
                        {identity => (
                          <label id={"builtin-identity-" + item.id} color={theme().muted} fontSize={13}>
                            {identity()}
                          </label>
                        )}
                      </Show>
                      <For each={props.state.workspace?.access?.links.filter(link => related(link, item.id)) ?? []}>
                        {link => (
                          <label color={theme().muted} fontSize={13}>
                            {link.capability + " · " + t(link.allowed ? "Allowed" : "Not allowed")}
                          </label>
                        )}
                      </For>
                      <Show when={props.state.workspace?.access?.links.some(link => related(link, item.id))
                        && !props.state.workspace?.access?.links.some(link => link.confirming)}>
                        <row>
                          <Action id={"builtin-connections-" + item.id} compact onClick={() => props.review(item)}>
                            Review connections
                          </Action>
                        </row>
                      </Show>
                    </column>
                  )}
                </Show>
              </column>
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

function AppList(props: PaneProps) {
  const [selected, setSelected] = createSignal<BuiltIn | undefined>(previous => {
    const workspace = props.state.workspace;
    return previous && workspace?.apps.some(app => app.name === previous.id)
      && workspace.access?.links.some(link => related(link, previous.id)) ? previous : undefined;
  });
  function back() {
    if (props.state.workspace?.access?.links.some(link => link.confirming)) {
      props.request("dismiss_provider_access");
    }
    setSelected(undefined);
  }
  // Mount only one copy of the Host-bound approval controls, including in a filtered review.
  return (
    <Show when={selected()} keyed fallback={
      <>
        <Show when={props.state.workspace?.access}>
          <Connections state={props.state} request={props.request} />
        </Show>
        <LocalPackages state={props.state} request={props.request} />
        <BuiltInApps state={props.state} request={props.request} review={item => setSelected(item)} />
      </>
    }>
      {app => (
        <column gap={12} minWidth={0} flexShrink={0}>
          <row gap={8} flexWrap={true}>
            <Action id="connections-back" compact onClick={back}>Back to apps</Action>
            <DestinationAction name={app.id} label={app.label} state={props.state} request={props.request} />
          </row>
          <Connections state={props.state} request={props.request} app={app} />
        </column>
      )}
    </Show>
  );
}

export function Apps(props: AppsProps) {
  return (
    <Show when={props.state.workspace?.managerAvailable && props.installedSearch} keyed fallback={
      <AppList state={props.state} request={props.request} />
    }>
      {search => (
        <column gap={12} minWidth={0} flexShrink={0}>
          <row>
            <Action id="apps-show-all" compact onClick={props.clearSearch}>Show all apps</Action>
          </row>
          <InstalledApps state={props.state} request={props.request} initialQuery={search.term} />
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
  "Installed apps": "已安装的应用",
  "Package management is unavailable in this session.": "此会话中无法使用包管理。",
  "Checking installed apps…": "正在检查已安装的应用…",
  "Some apps could not be read or verified. Check access to your profile and reopen Apps. Only verified entries are shown.": "部分应用无法读取或验证。请检查配置文件访问权限并重新打开“应用”。仅显示已验证的条目。",
  "No additional apps installed.": "没有安装其他应用。",
  "Open the Cavetto desktop app to check installed packages.": "打开 Cavetto 桌面应用以检查已安装的包。",
  "Back to results": "返回结果",
  "Selected · {id} · v{version}": "已选择 · {id} · v{version}",
  "This app is no longer in the verified list.": "此应用已不在已验证列表中。",
  "Select this ID in the package manager. Return here to check the result.": "在包管理器中选择此 ID。返回此处查看结果。",
  "Choose Manage packages and select this ID to change the installation.": "选择“管理包”并选择此 ID 以更改安装状态。",
  "Disable": "禁用",
  "Enable": "启用",
  "Uninstall": "卸载",
  "Restore previous version": "恢复上一个版本",
  "Local packages": "本地包",
  "Put a signed .cavetto package and its publisher .pub key with the same name in the app's imports folder.": "将签名的 .cavetto 包和同名发布者 .pub 公钥放入应用的 imports 文件夹。",
  "No packages waiting for import.": "没有等待导入的包。",
  "Capabilities": "能力",
  "Updates version {version}": "更新版本 {version}",
  "Review": "审核",
  "Install": "安装",
  "External source: GitHub/Gitee repository URL or npm package name": "外部来源：GitHub/Gitee 仓库 URL 或 npm 包名",
  "External source": "外部来源",
  "Browse": "浏览",
  "Releases": "发布版本",
  "Get": "获取",
  "Find installed apps": "查找已安装的应用",
  "Find by name, app ID or capability": "按名称、应用 ID 或能力查找",
  "No matching apps.": "没有匹配的应用。",
  "Review changes": "查看更改",
  "Close": "关闭",
  "Details": "详情",
  "Running in this workspace": "正在此工作区运行",
  "Checking": "检查中",
  "Package changed": "包已更改",
  "Disabled": "已禁用",
  "Publisher unverified": "发布者未验证",
  "Package unverified": "包未验证",
  "Open": "打开",
  "Focus on this app": "聚焦此应用",
  "Declared capabilities": "已声明的能力",
  "None": "无",
  "No manifest available.": "没有可用的清单。",
  "Unless denied, this app can use its private storage on launch, including retained data. This does not include Home files.": "除非被拒绝，否则此应用在启动时可以使用其私有存储，包括保留的数据。这不包括 Cavetto Home 文件。",
  "This app can ask you to select one RSS or Atom file (up to 2 MiB) in the system dialog. You choose each time. The app receives the text without the file name or path.": "此应用可以请求你在系统对话框中选择一个 RSS 或 Atom 文件（最大 2 MiB）。每次都由你选择。应用只接收文本，不包含文件名或路径。",
  "Capabilities that need your permission still require approval.": "需要你许可的能力仍需要批准。",
  "Publisher key · SHA-256": "发布者密钥 · SHA-256",
  "No verified publisher on record.": "没有已验证的发布者记录。",
  "Signed package · SHA-256": "已签名包 · SHA-256",
  "No verified package on record.": "没有已验证的包记录。",
  "{label} connections": "{label}连接",
  "App connections": "应用连接",
  "Connections are paused. Check profile access before reopening Cavetto.": "连接已暂停。请在重新打开 Cavetto 前检查配置文件访问权限。",
  "{reader} to {board}": "{reader}到{board}",
  "{board} to {files}": "{board}到{files}",
  "Allowed": "已允许",
  "Not allowed": "未允许",
  "Review access": "查看访问权限",
  "Revoke": "撤销",
  "Allow {board} to read the articles you add from {reader}, including their titles and text?": "允许{board}读取你从{reader}添加的文章，包括其标题和正文？",
  "Allow {files} to receive the selected article from {board} after you choose a save location?": "允许{files}在你选择保存位置后接收来自{board}的所选文章？",
  "Access applies to these installed versions. Revoking it does not delete existing files.": "访问权限适用于这些已安装版本。撤销不会删除现有文件。",
  "Cancel": "取消",
  "Allow sharing": "允许共享",
  "Allow saving": "允许保存",
  "Changing access requires a trusted desktop session.": "更改访问权限需要受信任的桌面会话。",
  "Built in": "内置",
  "Running": "运行中",
  "Stopped": "已停止",
  "Review connections": "查看连接",
  "Back to apps": "返回应用",
  "Show all apps": "显示所有应用",
});
