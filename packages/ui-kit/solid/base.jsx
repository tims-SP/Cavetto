import { createMemo, For, onSettled, Show } from "solid-js";
import { resolveButtonRecipe, resolveCardRecipe, themes, scales } from "../tokens.js";
import { emitMotion } from "../../../shared/scene.js";

export function Button(props) {
  const recipe = createMemo(() =>
    resolveButtonRecipe({ variant: props.variant, size: props.size, theme: props.theme })
  );
  return (
    <button
      id={props.id}
      testId={props.testId}
      role="button"
      label={props.label}
      disabled={!!props.disabled}
      background={recipe().background}
      color={recipe().color}
      borderColor={recipe().borderColor}
      borderWidth={recipe().borderWidth}
      padding={recipe().padding}
      fontSize={recipe().fontSize}
      radius={recipe().radius}
      stateRecipes={recipe().stateRecipes}
      onClick={(ev) => !props.disabled && props.onClick?.(ev)}
    >
      {props.children ?? props.label ?? "Button"}
    </button>
  );
}

export function ButtonGroup(props) {
  return (
    <row id={props.id} role="group" gap={2}>
      {props.children}
    </row>
  );
}

export function Badge(props) {
  const t = createMemo(() => themes[props.theme || "dark"] || themes.dark);
  const bg = createMemo(() =>
    props.variant === "destructive"
      ? t().destructive
      : props.variant === "secondary"
        ? t().secondary
        : t().primary
  );
  return (
    <panel id={props.id} role="status" background={bg()} color={t().primaryForeground} radius={scales.radius.full} padding={4} fontSize={scales.fontSize.xs}>
      <label>{props.children ?? props.label}</label>
    </panel>
  );
}

export function Card(props) {
  const r = createMemo(() => resolveCardRecipe(props.theme));
  const t = createMemo(() => themes[props.theme || "dark"] || themes.dark);
  return (
    <column id={props.id} role="region" background={r().background} color={r().color} borderColor={r().borderColor} borderWidth={r().borderWidth} radius={r().radius} padding={r().padding} gap={r().gap}>
      <Show when={props.title}>
        <label fontSize={scales.fontSize.lg} fontWeight="semibold">{props.title}</label>
      </Show>
      <Show when={props.description}>
        <label fontSize={scales.fontSize.xs} color={t().mutedForeground}>{props.description}</label>
      </Show>
      {props.children}
    </column>
  );
}

export function Alert(props) {
  const t = createMemo(() => themes[props.theme || "dark"] || themes.dark);
  const border = () => (props.variant === "destructive" ? t().destructive : t().border);
  return (
    <column id={props.id} role="alert" borderColor={border()} borderWidth={1} radius={scales.radius.md} padding={scales.spacing[3]} background={t().card}>
      <Show when={props.title}>
        <label fontWeight="semibold">{props.title}</label>
      </Show>
      {props.children}
    </column>
  );
}

export function AspectRatio(props) {
  const w = () => props.width || 240;
  const h = () => Math.round(w() / (props.ratio || 16 / 9));
  return <panel id={props.id} width={w()} height={h()} clip={true}>{props.children}</panel>;
}

export function Avatar(props) {
  const t = createMemo(() => themes[props.theme || "dark"] || themes.dark);
  const sz = () => props.size || 36;
  return (
    <panel id={props.id} width={sz()} height={sz()} radius={9999} clip={true} background={t().secondary} align="center" justify="center">
      <Show when={props.src} fallback={<label>{props.fallback || "?"}</label>}>
        <image src={props.src} alt={props.alt || "avatar"} fit={props.fit || "cover"} width={sz()} height={sz()} radius={9999} />
      </Show>
    </panel>
  );
}

export function Breadcrumb(props) {
  const items = () => props.items || [];
  return (
    <row id={props.id} role="navigation" name="Breadcrumb" gap={4}>
      <For each={items()}>
        {(it, idx) => (
          <row gap={4}>
            <Show when={idx() > 0}>
              <label>/</label>
            </Show>
            <label>{it.label ?? it}</label>
          </row>
        )}
      </For>
    </row>
  );
}

export function Empty(props) {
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

export function Item(props) {
  return (
    <row id={props.id} padding={8} gap={8} onClick={props.onClick}>
      {props.children ?? <label>{props.label}</label>}
    </row>
  );
}

export function Kbd(props) {
  return (
    <panel id={props.id} background={themes.dark.secondary} borderColor={themes.dark.border} borderWidth={1} radius={4} padding={4}>
      <label fontSize={11}>{props.children}</label>
    </panel>
  );
}

export function Marker(props) {
  return (
    <panel id={props.id} width={8} height={8} radius={9999} background={props.color || themes.dark.accent} />
  );
}

export function Progress(props) {
  const pct = createMemo(() => Math.max(0, Math.min(100, Number(props.value || 0))));
  return (
    <panel id={props.id} role="progressbar" value={pct()} width={props.width || 200} height={8} radius={4} background={themes.dark.secondary}>
      <panel width={`${pct()}%`} height={8} radius={4} background={themes.dark.primary} />
    </panel>
  );
}

export function Separator(props) {
  return <divider id={props.id} role="separator" />;
}

export function Skeleton(props) {
  let panelRef = null;
  onSettled(() => {
    if (panelRef && props.animated !== false) {
      emitMotion(panelRef, {
        trackId: `${props.id || "skeleton"}-shimmer`,
        elementId: props.id || "skeleton",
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
      ref={(el) => {
        panelRef = el;
      }}
    />
  );
}

export function Spinner(props) {
  const t = createMemo(() => themes[props.theme || "dark"] || themes.dark);
  let dotRef = null;
  onSettled(() => {
    if (dotRef) {
      emitMotion(dotRef, {
        trackId: `${props.id || "spinner"}-pulse`,
        elementId: props.id || "spinner",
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
        ref={(el) => {
          dotRef = el;
        }}
      />
      <label fontSize={12} color={t().mutedForeground}>{props.label || "Loading..."}</label>
    </row>
  );
}

const TYPOGRAPHY_SIZES = { h1: 24, h2: 20, h3: 16, p: 14, muted: 12 };

export function Typography(props) {
  const fs = () => TYPOGRAPHY_SIZES[props.variant || "p"] || 14;
  return <label id={props.id} fontSize={fs()} fontWeight={props.variant?.startsWith("h") ? "bold" : "normal"}>{props.children}</label>;
}

export function Direction(props) {
  return <panel id={props.id} direction={props.dir || "column"}>{props.children}</panel>;
}
