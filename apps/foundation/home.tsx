// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import { Action, applications, Heading, interaction, start, theme } from "./app.tsx";
import { registerMessages, t } from "./i18n.ts";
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

start<HomeState>({ placements: [], next_id: 1 }, (state, request) => {
  const [editing, setEditing] = createSignal(false);
  const [pendingReset, setPendingReset] = createSignal(false);
  const [selection, setSelection] = createSignal<number>();
  createEffect(() => state().storageDenied, denied => {
    if (denied) {
      setPendingReset(false);
      setSelection(undefined);
      setEditing(false);
    }
  });
  const count = () => state().placements.length;
  const full = () => count() >= MAX_WIDGETS;
  const visible = createMemo(() => state().placements.filter(entry => !entry.hidden));
  const position = createMemo(() => Math.max(0, state().placements.findIndex(item => item.id === selection())));
  const selected = () => state().placements[position()];
  const primary = () => state().primary !== false;
  const move = (step: number) => {
    const next = state().placements[(position() + step + count()) % count()];
    if (next) setSelection(next.id);
  };
  const edit = (edit: string) => {
    const id = selected()?.id;
    if (id === undefined) return;
    setSelection(id);
    request("home_edit", { edit, id });
  };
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
    setPendingReset(false);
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
                      name={t(app.label)} description={t(availability(app.id))} theme={theme().name}
                      stateRecipes={interaction()} onClick={() => open(app.id)}>
                      <column gap={9} minWidth={0} align="center">
                        <AppMark name={app.id} />
                        <label color={theme().ink} fontSize={15} fontWeight="semibold">{t(app.label)}</label>
                        <Show when={availability(app.id)}>
                          <label color={theme().warn} fontSize={12}>{t(availability(app.id))}</label>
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
          <label color={theme().muted} fontSize={13}>{t("Recently opened")}</label>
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
          <row gap={6} flexWrap={true}>
            <Action id="home-add-news" disabled={full()} compact
              onClick={() => request("home_add", { provider: "news" })}>Add news</Action>
            <Action id="home-add-files" disabled={full()} compact
              onClick={() => request("home_add", { provider: "files" })}>Add files</Action>
          </row>
          <Show when={full()}>
            <label color={theme().warn} fontSize={13}>{t("The canvas holds up to 20 widgets.")}</label>
          </Show>
          <Show when={selected()}>
            <label id="home-placement" color={theme().ink} fontSize={15}>
              {t("{position} / {count} · {provider} · {size}", {
                position: position() + 1,
                count: count(),
                provider: selected()?.provider ?? "",
                size: selected()?.size ?? "",
              }) + (selected()?.hidden ? " · " + t("hidden") : "")}
            </label>
            <row gap={6} flexWrap={true}>
              <Action id="home-prev" compact disabled={count() < 2} onClick={() => move(-1)}>Previous</Action>
              <Action id="home-next" compact disabled={count() < 2} onClick={() => move(1)}>Next</Action>
              <Action id="home-earlier" compact disabled={position() === 0} onClick={() => edit("earlier")}>Earlier</Action>
              <Action id="home-later" compact disabled={position() === count() - 1} onClick={() => edit("later")}>Later</Action>
              <Action id="home-resize" compact onClick={() => edit("resize")}>Resize</Action>
              <Action id="home-hide" compact onClick={() => edit("hide")}>{selected()?.hidden ? "Show" : "Hide"}</Action>
              <Action id="home-duplicate" compact disabled={full()} onClick={() => edit("duplicate")}>Duplicate</Action>
              <Action id="home-remove" compact danger onClick={() => edit("remove")}>Remove</Action>
            </row>
          </Show>
          <row gap={6} flexWrap={true}>
            <Show when={pendingReset()} fallback={
              <Action id="home-reset" quiet compact onClick={() => setPendingReset(true)}>Reset layout</Action>
            }>
              <Action id="home-reset-cancel" compact onClick={() => setPendingReset(false)}>Cancel</Action>
              <Action id="home-reset-confirm" compact danger onClick={() => {
                setPendingReset(false);
                setSelection(undefined);
                request("home_reset");
              }}>Restore default widgets</Action>
            </Show>
          </row>
        </column>
      </Show>
      <Show when={!state().storageDenied}>
        <row align="center" justify="between" flexWrap={true} gap={8}>
          <Heading level={2}>Canvas</Heading>
          <label id="home-count" color={theme().muted} fontSize={13}>
            {t("{visible} of {count} visible", { visible: visible().length, count: count() })
              + (layout() ? " · " + t(layout()) : "")}
          </label>
        </row>
        <row flexWrap={true} minWidth={0} gap={10}>
          <For each={visible()} fallback={
            <label color={theme().muted}>{t("Choose Edit canvas to show or add a widget.")}</label>
          }>
            {(item: Placement) => (
              <column id={"home-widget-" + item.id} gap={8} minWidth={152} flexGrow={1} flexShrink={1}
                width={item.size === "Wide" ? 480 : item.size === "Compact" ? 164 : 226}
                padding={14} radius={12} borderColor={theme().line} borderWidth={1} background={theme().paper}>
                <Heading level={3}>{target(item)?.label || "Unavailable widget"}</Heading>
                <Show when={item.size !== "Compact" || !target(item)}>
                  <label color={theme().muted} fontSize={13}>
                    {t(target(item)?.hint || "Remove this incompatible widget.")}
                  </label>
                </Show>
                <Show when={primary() && target(item)}>
                  <row>
                    <Action id={"home-open-" + item.id} compact onClick={() => open(target(item)?.id)}>Open</Action>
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

registerMessages("zh-CN", {
  "Feed reader": "订阅阅读器",
  "Browse articles and resume reading.": "浏览文章并继续阅读。",
  "Cavetto Home": "Cavetto 主目录",
  "Open your library or import a file.": "打开你的资料库或导入文件。",
  "Not installed": "未安装",
  "Disabled": "已禁用",
  "Needs attention": "需要处理",
  "Sidebar": "侧边栏",
  "Tabs": "标签页",
  "Split deck": "分屏",
  "Cavetto": "Cavetto",
  "Home": "首页",
  "Done": "完成",
  "Edit canvas": "编辑画布",
  "Recently opened": "最近打开",
  "Add news": "添加新闻",
  "Add files": "添加文件",
  "The canvas holds up to 20 widgets.": "画布最多可容纳 20 个小组件。",
  "{position} / {count} · {provider} · {size}": "{position} / {count} · {provider} · {size}",
  "hidden": "已隐藏",
  "Previous": "上一个",
  "Next": "下一个",
  "Earlier": "向前",
  "Later": "向后",
  "Resize": "调整大小",
  "Show": "显示",
  "Hide": "隐藏",
  "Duplicate": "复制",
  "Remove": "移除",
  "Reset layout": "重置布局",
  "Cancel": "取消",
  "Restore default widgets": "恢复默认小组件",
  "Canvas": "画布",
  "{visible} of {count} visible": "{count} 个小组件中 {visible} 个可见",
  "Choose Edit canvas to show or add a widget.": "选择“编辑画布”以显示或添加小组件。",
  "Unavailable widget": "不可用的小组件",
  "Remove this incompatible widget.": "移除此不兼容的小组件。",
  "Open": "打开",
});
