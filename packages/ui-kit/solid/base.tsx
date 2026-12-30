import { createMemo, For, onSettled, Show } from "solid-js";
import { resolveButtonRecipe, resolveCardRecipe, resolveTheme, themes, scales } from "../tokens.js";
import type { ButtonSize, ButtonVariant } from "../tokens.js";
import { emitMotion } from "../../../shared/scene.js";
import type { SceneNode } from "../../../shared/scene.js";
import { controlName, hasContent, liveChoice, type ControlProps } from "./control";

interface BaseProps { id?: string | undefined; children?: unknown; }
interface ButtonProps extends BaseProps, ControlProps {
  testId?: string; label?: unknown; variant?: ButtonVariant; size?: ButtonSize;
  role?: "button" | "link" | "menuitem" | "option" | "radio" | "tab";
  selected?: boolean | undefined;
  checked?: boolean | undefined;
  expanded?: boolean | undefined;
  loading?: boolean; loadingLabel?: string; onClick?: (ev: unknown) => void;
  /** Request an anchored menu from a secondary press, keyboard or touch hold. */
  onContextMenu?: ((event: {
    type: "contextmenu";
    point?: readonly [number, number] | null;
    stopPropagation(): void;
  }) => void) | undefined;
}
interface BadgeProps extends BaseProps { theme?: string; variant?: "default" | "secondary" | "destructive"; label?: unknown; }
interface CardProps extends BaseProps { theme?: string; title?: unknown; description?: unknown; }
interface AlertProps extends BaseProps { theme?: string; variant?: "default" | "destructive"; title?: unknown; }
interface AvatarProps extends BaseProps { theme?: string; size?: number; src?: string; alt?: string; fallback?: unknown; fit?: string; }
interface BreadcrumbItem { label?: string; }
interface BreadcrumbProps extends BaseProps { items?: Array<string | BreadcrumbItem>; }
interface EmptyProps extends BaseProps { title?: unknown; description?: unknown; }
interface ItemProps extends BaseProps { label?: unknown; onClick?: (ev?: unknown) => void; }
interface MarkerProps extends BaseProps { color?: string; }
interface ProgressProps extends BaseProps { name?: string | undefined; value?: number | string | undefined; width?: number; }
interface SkeletonProps extends BaseProps { animated?: boolean; repeatCount?: number; width?: number | string; height?: number; }
interface SpinnerProps extends BaseProps { theme?: string; repeatCount?: number; label?: unknown; }
interface TypographyProps extends BaseProps { selectable?: boolean | undefined; variant?: keyof typeof TYPOGRAPHY; }
interface DirectionProps extends BaseProps { dir?: "row" | "column"; }

/** UI Kit primitive for the `Button` component. */
export function Button(props: ButtonProps) {
  const recipe = createMemo(() =>
    resolveButtonRecipe({ variant: props.variant, size: props.size, theme: props.theme })
  );
  const active = liveChoice(() => !props.disabled && !props.loading);
  const contextMenu: ButtonProps["onContextMenu"] = event => {
    if (active(event)) props.onContextMenu?.(event);
  };
  return (
    <button
      id={props.id}
      testId={props.testId}
      role={props.role ?? "button"}
      selected={props.selected}
      checked={props.checked}
      expanded={props.expanded}
      minWidth={24}
      minHeight={24}
      label={props.label}
      name={controlName(props.name)}
      theme={props.theme}
      description={props.description}
      autoFocus={props.autoFocus}
      focusable={props.focusable}
      tabIndex={props.tabIndex}
      onFocus={props.onFocus}
      onBlur={props.onBlur}
      busy={!!props.loading}
      disabled={!!props.disabled || !!props.loading}
      background={recipe().background}
      color={recipe().color}
      borderColor={recipe().borderColor}
      borderWidth={recipe().borderWidth}
      padding={recipe().padding}
      fontSize={recipe().fontSize}
      radius={recipe().radius}
      stateRecipes={recipe().stateRecipes}
      onContextMenu={props.disabled || props.loading || !props.onContextMenu ? undefined : contextMenu}
      onClick={(event: unknown) => { if (active(event)) props.onClick?.(event); }}
    >
      {props.loading && props.loadingLabel ? props.loadingLabel : props.children ?? props.label ?? "Button"}
    </button>
  );
}

/** UI Kit primitive for the `ButtonGroup` component. */
export function ButtonGroup(props: BaseProps) {
  return (
    <row id={props.id} role="group" gap={2}>
      {props.children}
    </row>
  );
}

/** UI Kit primitive for the `Badge` component. */
export function Badge(props: BadgeProps) {
  const t = createMemo(() => resolveTheme(props.theme));
  const fill = () => props.variant === "secondary" || props.variant === "destructive" ? props.variant : "primary";
  const color = () => t()[props.variant === "destructive" ? "destructiveForeground" :
    props.variant === "secondary" ? "secondaryForeground" : "primaryForeground"];
  return (
    <panel id={props.id} role="status" background={t()[fill()]} color={color()} radius={scales.radius.full} padding={4} fontSize={scales.fontSize.xs}>
      <label>{props.children ?? props.label}</label>
    </panel>
  );
}

/** UI Kit primitive for the `Card` component. */
export function Card(props: CardProps) {
  const r = createMemo(() => resolveCardRecipe(props.theme));
  const name = createMemo(() => {
    const title = props.title;
    if (typeof title === "number" && Number.isFinite(title)) return String(title);
    return typeof title === "string" ? controlName(title) : undefined;
  });
  return (
    <column id={props.id} role={name() ? "region" : undefined} name={name()}
      background={r().background} color={r().color} borderColor={r().borderColor}
      borderWidth={r().borderWidth} radius={r().radius} padding={r().padding} gap={r().gap}>
      <Show when={hasContent(props.title)}>
        <label fontSize={scales.fontSize.lg} fontWeight="semibold">{props.title}</label>
      </Show>
      <Show when={props.description}>
        <label fontSize={scales.fontSize.xs} color={t().mutedForeground}>{props.description}</label>
      </Show>
      {props.children}
    </column>
  );
}

/** UI Kit primitive for the `Alert` component. */
export function Alert(props: AlertProps) {
  const t = createMemo(() => resolveTheme(props.theme));
  const border = () => (props.variant === "destructive" ? t().destructive : t().border);
  return (
    <column id={props.id} role="alert" borderColor={border()} borderWidth={1} radius={scales.radius.md} padding={scales.spacing[3]} background={t().card} color={t().cardForeground}>
      <Show when={props.title}>
        <label fontWeight="semibold">{props.title}</label>
      </Show>
      {props.children}
    </column>
  );
}

/** UI Kit primitive for the `AspectRatio` component. */
export function AspectRatio(props: BaseProps & { width?: number; ratio?: number }) {
  const w = () => props.width || 240;
  const h = () => Math.round(w() / (props.ratio || 16 / 9));
  return <panel id={props.id} width={w()} height={h()} clip={true}>{props.children}</panel>;
}

/** UI Kit primitive for the `Avatar` component. */
export function Avatar(props: AvatarProps) {
  const t = createMemo(() => resolveTheme(props.theme));
  const sz = () => props.size || 36;
  return (
    <panel id={props.id} width={sz()} height={sz()} radius={9999} clip={true} background={t().secondary} color={t().secondaryForeground} align="center" justify="center">
      <Show when={props.src} fallback={<label>{props.fallback || "?"}</label>}>
        <image src={props.src} alt={props.alt || "avatar"} fit={props.fit || "cover"} width={sz()} height={sz()} radius={9999} />
      </Show>
    </panel>
  );
}

/** UI Kit primitive for the `Breadcrumb` component. */
export function Breadcrumb(props: BreadcrumbProps) {
  const items = () => props.items || [];
  return (
    <row id={props.id} role="navigation" name="Breadcrumb" gap={4}>
      <For each={items()}>
        {(it, idx) => (
          <row gap={4}>
            <Show when={idx() > 0}>
              <label>/</label>
            </Show>
            <label>{typeof it === "string" ? it : (it.label ?? "")}</label>
          </row>
        )}
      </For>
    </row>
  );
}

/** UI Kit primitive for the `Empty` component. */
export function Empty(props: EmptyProps) {
  return (
    <column id={props.id} padding={16} align="center" justify="center" gap={8}>
      <label fontWeight="semibold">{props.title || "Empty"}</label>
      <Show when={props.description}>
        <label fontSize={12}>{props.description}</label>
      </Show>
      {props.children}
    </column>
  );
}

/** UI Kit primitive for the `Item` component. */
export function Item(props: ItemProps) {
  const current = liveChoice(() => props.onClick);
  const click = (event: unknown) => current(event)?.(event);
  return (
    <row id={props.id} padding={8} gap={8} onClick={props.onClick ? click : undefined}>
      {props.children ?? <label>{props.label}</label>}
    </row>
  );
}

/** UI Kit primitive for the `Kbd` component. */
export function Kbd(props: BaseProps) {
  return (
    <panel id={props.id} background={themes.dark.secondary} color={themes.dark.secondaryForeground} borderColor={themes.dark.border} borderWidth={1} radius={4} padding={4}>
      <label fontSize={11}>{props.children}</label>
    </panel>
  );
}

/** UI Kit primitive for the `Marker` component. */
export function Marker(props: MarkerProps) {
  return (
    <panel id={props.id} width={8} height={8} radius={9999} background={props.color || themes.dark.accent} />
  );
}

/** UI Kit primitive for the `Progress` component. */
export function Progress(props: ProgressProps) {
  const pct = createMemo(() => {
    const raw = props.value;
    if (raw == null || (typeof raw === "string" && !raw.trim())) return undefined;
    const value = Number(raw);
    return Number.isFinite(value) ? Math.max(0, Math.min(100, value)) : undefined;
  });
  return (
    <panel id={props.id} role="progressbar" name={controlName(props.name)} value={pct()}
      width={props.width || 200} height={8} radius={4} background={themes.dark.secondary}>
      <panel width={`${pct() ?? 0}%`} height={8} radius={4} background={themes.dark.primary} />
    </panel>
  );
}

/** UI Kit primitive for the `Separator` component. */
export function Separator(props: BaseProps) {
  return <divider id={props.id} role="separator" />;
}

/** UI Kit primitive for the `Skeleton` component. */
export function Skeleton(props: SkeletonProps) {
  let panelRef: SceneNode | null = null;
  onSettled(() => {
    if (panelRef && props.animated !== false) {
      // Let emitMotion scope an anonymous target and track to this node.
      emitMotion(panelRef, {
        trackId: props.id ? `${props.id}-shimmer` : undefined,
        elementId: props.id,
        channel: "opacity",
        from: 0.35,
        to: 0.9,
        durationMs: 650,
        easing: "ease_in_out",
        repeatCount: props.repeatCount ?? 3,
        autoReverse: true,
      });
    }
  });
  return (
    <panel
      id={props.id}
      width={props.width || 120}
      height={props.height || 16}
      radius={4}
      background={themes.dark.secondary}
      opacity={0.55}
      ref={(el: SceneNode) => {
        panelRef = el;
      }}
    />
  );
}

/** UI Kit primitive for the `Spinner` component. */
export function Spinner(props: SpinnerProps) {
  const t = createMemo(() => resolveTheme(props.theme));
  let dotRef: SceneNode | null = null;
  onSettled(() => {
    if (dotRef) {
      emitMotion(dotRef, {
        trackId: props.id ? `${props.id}-pulse` : undefined,
        elementId: props.id,
        channel: "opacity",
        from: 0.35,
        to: 1.0,
        durationMs: 420,
        easing: "ease_in_out",
        repeatCount: props.repeatCount ?? 3,
        autoReverse: true,
      });
    }
  });
  return (
    <row id={props.id} role="status" busy={true} gap={6} align="center">
      <panel
        width={14}
        height={14}
        radius={9999}
        borderColor={t().primary}
        borderWidth={2}
        background={t().secondary}
        ref={(el: SceneNode) => {
          dotRef = el;
        }}
      />
      <label fontSize={12} color={t().mutedForeground}>{props.label || "Loading..."}</label>
    </row>
  );
}

const TYPOGRAPHY = {
  h1: { size: 24, role: "heading", level: 1 },
  h2: { size: 20, role: "heading", level: 2 },
  h3: { size: 16, role: "heading", level: 3 },
  p: { size: 14, role: "paragraph", level: undefined },
  muted: { size: 12, role: undefined, level: undefined },
} as const;

/** UI Kit primitive for the `Typography` component. */
export function Typography(props: TypographyProps) {
  const style = () => TYPOGRAPHY[props.variant ?? "p"] ?? TYPOGRAPHY.p;
  return (
    <label id={props.id} selectable={props.selectable} role={style().role} aria-level={style().level}
      fontSize={style().size} fontWeight={style().level ? "bold" : "normal"}>
      {props.children}
    </label>
  );
}

/** UI Kit primitive for the `Direction` component. */
export function Direction(props: DirectionProps) {
  return <panel id={props.id} direction={props.dir || "column"}>{props.children}</panel>;
}
