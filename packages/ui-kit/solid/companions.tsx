import { For, Show } from "solid-js";
import { liveChoice } from "./control";
import { scales, resolveTheme } from "../tokens.js";

interface ThemeProp { theme?: string | undefined; }
const themeOf = (p: ThemeProp) => resolveTheme(p.theme);

interface TitleBarProps extends ThemeProp {
  id?: string | undefined; leading?: unknown; title?: unknown; subtitle?: unknown;
  children?: unknown; actions?: unknown; showControls?: boolean | undefined;
  onMinimize?: (() => void) | undefined; onMaximize?: (() => void) | undefined; onClose?: (() => void) | undefined;
}
/** UI Kit primitive for the `TitleBar` component. */
export function TitleBar(props: TitleBarProps) {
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
      color={t().cardForeground}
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

interface ToolbarItem { id?: string | undefined; label?: unknown; active?: boolean | undefined; disabled?: boolean | undefined; onSelect?: ((item: ToolbarItem) => void) | undefined; }
interface ToolbarProps extends ThemeProp { id?: string | undefined; orientation?: string | undefined; items?: ToolbarItem[] | undefined; children?: unknown; }
/** UI Kit primitive for the `Toolbar` component. */
export function Toolbar(props: ToolbarProps) {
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
      color={t().mutedForeground}
      borderColor={t().border}
      borderWidth={1}
      align="center"
    >
      <For each={props.items || []} keyed={item => item.id ?? item}>
        {item => {
          const current = liveChoice(item);
          function select() {
            const tool = current();
            if (tool && !tool.disabled) tool.onSelect?.(tool);
          }
          return (
            <button
              id={item().id}
              selected={!!item().active}
              disabled={!!item().disabled}
              onClick={select}
            >
              {item().label}
            </button>
          );
        }}
      </For>
      {props.children}
    </row>
  );
}

interface SplitPaneProps extends ThemeProp {
  id?: string | undefined; ratio?: number | string | undefined; minPaneWidth?: number | string | undefined;
  orientation?: string | undefined; width?: number | string | undefined; height?: number | string | undefined;
  left?: unknown; right?: unknown; onRatioChange?: ((ratio: number) => void) | undefined;
}
/** UI Kit primitive for the `SplitPane` component. */
export function SplitPane(props: SplitPaneProps) {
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
        color={t().cardForeground}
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
        color={t().cardForeground}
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

type StatusItem = string | { label: string; value: unknown };
interface StatusBarProps extends ThemeProp { id?: string | undefined; leftText?: unknown; status?: unknown; rightText?: unknown; items?: StatusItem[] | undefined; children?: unknown; }
/** UI Kit primitive for the `StatusBar` component. */
export function StatusBar(props: StatusBarProps) {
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
      color={t().mutedForeground}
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
          {(it: StatusItem) => <label fontSize={11} color={t().mutedForeground}>{typeof it === "string" ? it : `${it.label}: ${it.value}`}</label>}
        </For>
        <Show when={props.rightText}>
          <label fontSize={11} color={t().mutedForeground}>{props.rightText}</label>
        </Show>
      </row>
    </row>
  );
}

interface TreeItem { id: string; label: string; children?: TreeItem[] | undefined; }
interface FlatTreeRow { item: TreeItem; depth: number; hasKids: boolean; isExp: boolean; }
function flattenTree(items: TreeItem[] | undefined, expandedSet: Set<string>, depth = 0, out: FlatTreeRow[] = []) {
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

interface TreeViewProps extends ThemeProp { id?: string | undefined; items?: TreeItem[] | undefined; expandedIds?: string[] | undefined; selectedId?: string | undefined; onToggle?: ((id: string) => void) | undefined; onSelect?: ((id: string) => void) | undefined; }
/** UI Kit primitive for the `TreeView` component. */
export function TreeView(props: TreeViewProps) {
  const t = () => themeOf(props);
  const rows = () => flattenTree(props.items, new Set(props.expandedIds || []));
  return (
    <column
      id={props.id}
      role="tree"
      gap={2}
      padding={6}
      background={t().card}
      color={t().cardForeground}
      borderColor={t().border}
      borderWidth={1}
      radius={scales.radius.md}
    >
      {/* Rune keeps focus by numeric node while the button is visible. */}
      <For each={rows()} keyed={row => row.item.id}>
        {row => {
          const current = liveChoice(row);
          return <row
            id={props.id ? `${props.id}-row-${row().item.id}` : undefined}
            padding={[2, 6, 2, 6 + row().depth * 14]}
            gap={4}
            align="center"
          >
            <Show when={row().hasKids}>
              <button
                id={props.id ? `${props.id}-toggle-${row().item.id}` : undefined}
                name={`${row().isExp ? "Collapse" : "Expand"} ${row().item.label}`}
                expanded={row().isExp}
                onClick={() => {
                  const entry = current();
                  if (entry?.hasKids) props.onToggle?.(entry.item.id);
                }}
              >
                {row().isExp ? "v" : ">"}
              </button>
            </Show>
            <button
              id={props.id ? `${props.id}-item-${row().item.id}` : undefined}
              role="treeitem"
              name={row().item.label}
              expanded={row().hasKids ? row().isExp : undefined}
              selected={props.selectedId === row().item.id}
              onClick={() => {
                const item = current()?.item;
                if (item) props.onSelect?.(item.id);
              }}
            >
              {row().item.label}
            </button>
          </row>;
        }}
      </For>
    </column>
  );
}

interface SafeAreaProps extends ThemeProp { id?: string | undefined; width?: number | string | undefined; height?: number | string | undefined; top?: number | undefined; right?: number | undefined; bottom?: number | undefined; left?: number | undefined; background?: string | undefined; children?: unknown; }
/** UI Kit primitive for the `SafeArea` component. */
export function SafeArea(props: SafeAreaProps) {
  const t = () => themeOf(props);
  return (
    <column
      id={props.id}
      role="region"
      width={props.width}
      height={props.height}
      padding={[props.top ?? 12, props.right ?? 12, props.bottom ?? 12, props.left ?? 12]}
      background={props.background ?? t().background}
      color={props.background ? undefined : t().foreground}
      borderColor={t().border}
      borderWidth={1}
      radius={scales.radius.lg}
      gap={8}
    >
      {props.children}
    </column>
  );
}

interface TopBarProps extends ThemeProp { id?: string | undefined; canGoBack?: boolean | undefined; onBack?: (() => void) | undefined; backLabel?: unknown; title?: unknown; subtitle?: unknown; rightAction?: unknown; children?: unknown; }
/** UI Kit primitive for the `TopBar` component. */
export function TopBar(props: TopBarProps) {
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
      color={t().cardForeground}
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

interface TabItem { id: string; label: string; badge?: string | number | null | undefined; }
interface BottomTabBarProps extends ThemeProp { id?: string | undefined; items?: TabItem[] | undefined; activeId?: string | undefined; onChange?: ((id: string) => void) | undefined; }
/** UI Kit primitive for the `BottomTabBar` component. */
export function BottomTabBar(props: BottomTabBarProps) {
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
      color={t().cardForeground}
      borderColor={t().border}
      borderWidth={1}
      radius={scales.radius.md}
    >
      <For each={props.items || []} keyed={item => item.id}>
        {item => {
          const current = liveChoice(item);
          return <button
            id={props.id ? `${props.id}-${item().id}` : undefined}
            role="tab"
            selected={props.activeId === item().id}
            flex={1}
            background={props.activeId === item().id ? t().primary : t().secondary}
            color={props.activeId === item().id ? t().primaryForeground : t().secondaryForeground}
            onClick={() => {
              const tab = current();
              if (tab && props.activeId !== tab.id) props.onChange?.(tab.id);
            }}
          >
            {item().badge !== null && item().badge !== undefined
              ? `${item().label} (${item().badge})` : item().label}
          </button>;
        }}
      </For>
    </row>
  );
}

interface SheetAction { id?: string | undefined; label?: unknown; variant?: string | undefined; closeOnSelect?: boolean | undefined; onSelect?: (() => void) | undefined; }
interface ActionSheetProps extends ThemeProp { id?: string | undefined; open?: boolean | undefined; title?: unknown; description?: unknown; cancelLabel?: unknown; actions?: SheetAction[] | undefined; onOpenChange?: ((open: boolean) => void) | undefined; }
/** UI Kit primitive for the `ActionSheet` component. */
export function ActionSheet(props: ActionSheetProps) {
  const t = () => themeOf(props);
  return (
    <column id={props.id ? `${props.id}-root` : undefined}>
      <Show when={props.open}>
        <overlay_scope
          id={props.id}
          overlayScope="sheet"
          background={t().popover}
          color={t().popoverForeground}
          modal={true}
          open={true}
          dismissOnEscape={true}
          dismissOnOutside={true}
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
                {(act: SheetAction, idx: () => number) => (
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

interface BottomSheetProps extends ThemeProp { id?: string | undefined; open?: boolean | undefined; title?: unknown; description?: unknown; snapHeight?: number | undefined; children?: unknown; onOpenChange?: ((open: boolean) => void) | undefined; }
/** UI Kit primitive for the `BottomSheet` component. */
export function BottomSheet(props: BottomSheetProps) {
  const t = () => themeOf(props);
  return (
    <column id={props.id ? `${props.id}-root` : undefined}>
      <Show when={props.open}>
        <overlay_scope
          id={props.id}
          overlayScope="sheet"
          background={t().popover}
          color={t().popoverForeground}
          modal={true}
          open={true}
          dismissOnEscape={true}
          dismissOnOutside={true}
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
