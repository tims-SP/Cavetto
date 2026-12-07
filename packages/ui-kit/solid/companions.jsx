import { For, Show } from "solid-js";
import { themes, scales } from "../tokens.js";

const themeOf = (p) => themes[p.theme || "dark"] || themes.dark;

export function TitleBar(props) {
  const t = () => themeOf(props);
  return (
    <row
      id={props.id}
      role="banner"
      height={40}
      padding={[6, 12, 6, 12]}
      gap={10}
      align="center"
      justify="between"
      background={t().card}
      borderColor={t().border}
      borderWidth={1}
      radius={scales.radius.md}
    >
      <row gap={8} align="center">
        {props.leading}
        <column gap={1}>
          <label fontSize={13} fontWeight="semibold">{props.title || "Cavetto Window"}</label>
          <Show when={props.subtitle}>
            <label fontSize={11} color={t().mutedForeground}>{props.subtitle}</label>
          </Show>
        </column>
      </row>
      <row gap={6} align="center">
        {props.children}
        {props.actions}
        <Show when={props.showControls || props.onMinimize || props.onMaximize || props.onClose}>
          <row gap={4}>
            <Show when={props.onMinimize}>
              <button id={props.id ? `${props.id}-min-btn` : undefined} onClick={() => props.onMinimize?.()}>_</button>
            </Show>
            <Show when={props.onMaximize}>
              <button id={props.id ? `${props.id}-max-btn` : undefined} onClick={() => props.onMaximize?.()}>[]</button>
            </Show>
            <Show when={props.onClose}>
              <button id={props.id ? `${props.id}-close-btn` : undefined} onClick={() => props.onClose?.()}>x</button>
            </Show>
          </row>
        </Show>
      </row>
    </row>
  );
}

export function Toolbar(props) {
  const t = () => themeOf(props);
  return (
    <row
      id={props.id}
      role="toolbar"
      direction={props.orientation === "vertical" ? "column" : "row"}
      gap={6}
      padding={6}
      radius={scales.radius.md}
      background={t().muted}
      borderColor={t().border}
      borderWidth={1}
      align="center"
    >
      <For each={props.items || []}>
        {(it) => (
          <button
            id={it.id}
            selected={!!it.active}
            disabled={!!it.disabled}
            onClick={() => !it.disabled && it.onSelect?.(it)}
          >
            {it.label}
          </button>
        )}
      </For>
      {props.children}
    </row>
  );
}

export function SplitPane(props) {
  const t = () => themeOf(props);
  const ratio = () => Math.max(0.15, Math.min(0.85, Number(props.ratio ?? 0.4)));
  const minW = () => Number(props.minPaneWidth ?? 140);
  const isVert = () => props.orientation === "vertical";
  return (
    <panel
      id={props.id}
      direction={isVert() ? "column" : "row"}
      gap={6}
      width={props.width || "100%"}
      minHeight={props.height || 140}
    >
      <panel
        id={props.id ? `${props.id}-primary` : undefined}
        flex={ratio()}
        minWidth={isVert() ? undefined : minW()}
        background={t().card}
        borderColor={t().border}
        borderWidth={1}
        radius={scales.radius.md}
        padding={8}
      >
        {props.left}
      </panel>
      <row
        id={props.id ? `${props.id}-splitter` : undefined}
        role="separator"
        direction={isVert() ? "row" : "column"}
        gap={4}
        align="center"
        justify="center"
      >
        <Show when={props.onRatioChange}>
          <button
            id={props.id ? `${props.id}-shrink-btn` : undefined}
            onClick={() => props.onRatioChange?.(Math.max(0.2, Math.round((ratio() - 0.1) * 100) / 100))}
          >
            -
          </button>
        </Show>
        <divider />
        <Show when={props.onRatioChange}>
          <button
            id={props.id ? `${props.id}-grow-btn` : undefined}
            onClick={() => props.onRatioChange?.(Math.min(0.8, Math.round((ratio() + 0.1) * 100) / 100))}
          >
            +
          </button>
        </Show>
      </row>
      <panel
        id={props.id ? `${props.id}-secondary` : undefined}
        flex={Math.max(0.15, 1 - ratio())}
        minWidth={isVert() ? undefined : minW()}
        background={t().card}
        borderColor={t().border}
        borderWidth={1}
        radius={scales.radius.md}
        padding={8}
      >
        {props.right}
      </panel>
    </panel>
  );
}

export function StatusBar(props) {
  const t = () => themeOf(props);
  return (
    <row
      id={props.id}
      role="status"
      height={28}
      padding={[4, 10, 4, 10]}
      gap={12}
      align="center"
      justify="between"
      background={t().muted}
      borderColor={t().border}
      borderWidth={1}
      radius={scales.radius.sm}
    >
      <row gap={8} align="center">
        <label fontSize={11} color={t().mutedForeground}>{props.leftText ?? props.status ?? "Ready"}</label>
        {props.children}
      </row>
      <row gap={8} align="center">
        <For each={props.items || []}>
          {(it) => <label fontSize={11} color={t().mutedForeground}>{typeof it === "string" ? it : `${it.label}: ${it.value}`}</label>}
        </For>
        <Show when={props.rightText}>
          <label fontSize={11} color={t().mutedForeground}>{props.rightText}</label>
        </Show>
      </row>
    </row>
  );
}

function flattenTree(items, expandedSet, depth = 0, out = []) {
  for (const item of items || []) {
    const hasKids = Array.isArray(item.children) && item.children.length > 0;
    const isExp = expandedSet.has(item.id);
    out.push({ item, depth, hasKids, isExp });
    if (hasKids && isExp) {
      flattenTree(item.children, expandedSet, depth + 1, out);
    }
  }
  return out;
}

export function TreeView(props) {
  const t = () => themeOf(props);
  const rows = () => flattenTree(props.items, new Set(props.expandedIds || []));
  return (
    <column
      id={props.id}
      role="tree"
      gap={2}
      padding={6}
      background={t().card}
      borderColor={t().border}
      borderWidth={1}
      radius={scales.radius.md}
    >
      <For each={rows()}>
        {({ item, depth, hasKids, isExp }) => (
          <row
            id={props.id ? `${props.id}-row-${item.id}` : undefined}
            padding={[2, 6, 2, 6 + depth * 14]}
            gap={4}
            align="center"
          >
            <Show when={hasKids}>
              <button
                id={props.id ? `${props.id}-toggle-${item.id}` : undefined}
                onClick={() => props.onToggle?.(item.id)}
              >
                {isExp ? "v" : ">"}
              </button>
            </Show>
            <button
              id={props.id ? `${props.id}-item-${item.id}` : undefined}
              role="treeitem"
              selected={props.selectedId === item.id}
              onClick={() => props.onSelect?.(item.id)}
            >
              {item.label}
            </button>
          </row>
        )}
      </For>
    </column>
  );
}

export function SafeArea(props) {
  const t = () => themeOf(props);
  return (
    <column
      id={props.id}
      role="region"
      width={props.width}
      height={props.height}
      padding={[props.top ?? 12, props.right ?? 12, props.bottom ?? 12, props.left ?? 12]}
      background={props.background ?? t().background}
      borderColor={t().border}
      borderWidth={1}
      radius={scales.radius.lg}
      gap={8}
    >
      {props.children}
    </column>
  );
}

export function TopBar(props) {
  const t = () => themeOf(props);
  return (
    <row
      id={props.id}
      role="banner"
      height={46}
      padding={[6, 12, 6, 12]}
      gap={10}
      align="center"
      justify="between"
      background={t().card}
      borderColor={t().border}
      borderWidth={1}
      radius={scales.radius.md}
    >
      <row gap={8} align="center">
        <Show when={props.canGoBack}>
          <button id={props.id ? `${props.id}-back` : undefined} onClick={() => props.onBack?.()}>
            {props.backLabel || "Back"}
          </button>
        </Show>
        <column gap={1}>
          <label fontSize={14} fontWeight="semibold">{props.title || "Screen"}</label>
          <Show when={props.subtitle}>
            <label fontSize={11} color={t().mutedForeground}>{props.subtitle}</label>
          </Show>
        </column>
      </row>
      <row gap={6} align="center">
        {props.rightAction}
        {props.children}
      </row>
    </row>
  );
}

export function BottomTabBar(props) {
  const t = () => themeOf(props);
  return (
    <row
      id={props.id}
      role="tablist"
      height={48}
      padding={[4, 8, 4, 8]}
      gap={6}
      align="center"
      justify="around"
      background={t().card}
      borderColor={t().border}
      borderWidth={1}
      radius={scales.radius.md}
    >
      <For each={props.items || []}>
        {(it) => (
          <button
            id={props.id ? `${props.id}-${it.id}` : undefined}
            role="tab"
            selected={props.activeId === it.id}
            flex={1}
            background={props.activeId === it.id ? t().primary : t().secondary}
            color={props.activeId === it.id ? t().primaryForeground : t().secondaryForeground}
            onClick={() => props.onChange?.(it.id)}
          >
            {it.badge != null ? `${it.label} (${it.badge})` : it.label}
          </button>
        )}
      </For>
    </row>
  );
}

export function ActionSheet(props) {
  const t = () => themeOf(props);
  return (
    <column id={props.id ? `${props.id}-root` : undefined}>
      <Show when={props.open}>
        <overlay_scope
          id={props.id}
          overlayScope="sheet"
          modal={true}
          open={true}
          dismissOnEscape={true}
          dismissOnOutside={true}
          exitDurationMs={180}
          exitOffsetY={18}
          onDismiss={() => props.onOpenChange?.(false)}
        >
          <column gap={8} padding={12} minWidth={280}>
            <Show when={props.title}>
              <label fontSize={15} fontWeight="semibold">{props.title}</label>
            </Show>
            <Show when={props.description}>
              <label fontSize={12} color={t().mutedForeground}>{props.description}</label>
            </Show>
            <column gap={6}>
              <For each={props.actions || []}>
                {(act, idx) => (
                  <button
                    id={act.id || (props.id ? `${props.id}-action-${idx()}` : undefined)}
                    background={act.variant === "destructive" ? t().destructive : t().secondary}
                    color={act.variant === "destructive" ? t().destructiveForeground : t().secondaryForeground}
                    onClick={() => {
                      act.onSelect?.();
                      if (act.closeOnSelect !== false) props.onOpenChange?.(false);
                    }}
                  >
                    {act.label}
                  </button>
                )}
              </For>
            </column>
            <button
              id={props.id ? `${props.id}-cancel` : undefined}
              onClick={() => props.onOpenChange?.(false)}
            >
              {props.cancelLabel || "Cancel"}
            </button>
          </column>
        </overlay_scope>
      </Show>
    </column>
  );
}

export function BottomSheet(props) {
  const t = () => themeOf(props);
  return (
    <column id={props.id ? `${props.id}-root` : undefined}>
      <Show when={props.open}>
        <overlay_scope
          id={props.id}
          overlayScope="sheet"
          modal={true}
          open={true}
          dismissOnEscape={true}
          dismissOnOutside={true}
          exitDurationMs={180}
          exitOffsetY={24}
          onDismiss={() => props.onOpenChange?.(false)}
        >
          <column gap={8} padding={12} minWidth={320} minHeight={props.snapHeight || 200}>
            <row justify="center">
              <panel width={40} height={4} radius={9999} background={t().border} />
            </row>
            <row justify="between" align="center">
              <label fontSize={15} fontWeight="semibold">{props.title || "Sheet"}</label>
              <button
                id={props.id ? `${props.id}-close` : undefined}
                onClick={() => props.onOpenChange?.(false)}
              >
                Close
              </button>
            </row>
            <Show when={props.description}>
              <label fontSize={12} color={t().mutedForeground}>{props.description}</label>
            </Show>
            {props.children}
          </column>
        </overlay_scope>
      </Show>
    </column>
  );
}
