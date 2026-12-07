import { resolveButtonRecipe, resolveCardRecipe, themes, scales } from "../tokens.js";
import { emitMotion } from "../../../shared/scene.js";

export function Button(props) {
  const recipe = () => resolveButtonRecipe({ variant: props.variant, size: props.size, theme: props.theme });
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
  const t = () => themes[props.theme || "dark"] || themes.dark;
  const bg = () => (props.variant === "destructive" ? t().destructive : props.variant === "secondary" ? t().secondary : t().primary);
  return (
    <panel id={props.id} role="status" background={bg()} color={t().primaryForeground} radius={scales.radius.full} padding={4} fontSize={scales.fontSize.xs}>
      <label>{props.children ?? props.label}</label>
    </panel>
  );
}

export function Card(props) {
  const r = () => resolveCardRecipe(props.theme);
  const t = () => themes[props.theme || "dark"] || themes.dark;
  return (
    <column id={props.id} role="region" background={r().background} color={r().color} borderColor={r().borderColor} borderWidth={r().borderWidth} radius={r().radius} padding={r().padding} gap={r().gap}>
      {props.title && <label fontSize={scales.fontSize.lg} fontWeight="semibold">{props.title}</label>}
      {props.description && <label fontSize={scales.fontSize.xs} color={t().mutedForeground}>{props.description}</label>}
      {props.children}
    </column>
  );
}

export function Alert(props) {
  const t = () => themes[props.theme || "dark"] || themes.dark;
  const border = () => (props.variant === "destructive" ? t().destructive : t().border);
  return (
    <column id={props.id} role="alert" borderColor={border()} borderWidth={1} radius={scales.radius.md} padding={scales.spacing[3]} background={t().card}>
      {props.title && <label fontWeight="semibold">{props.title}</label>}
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
  const t = () => themes[props.theme || "dark"] || themes.dark;
  const sz = () => props.size || 36;
  return (
    <panel id={props.id} width={sz()} height={sz()} radius={9999} clip={true} background={t().secondary} align="center" justify="center">
      {props.src ? <image src={props.src} alt={props.alt || "avatar"} fit={props.fit || "cover"} width={sz()} height={sz()} radius={9999} /> : <label>{props.fallback || "?"}</label>}
    </panel>
  );
}

export function Breadcrumb(props) {
  const items = () => props.items || [];
  return (
    <row id={props.id} role="navigation" name="Breadcrumb" gap={4}>
      {items().map((it, idx) => (
        <row gap={4}>
          {idx > 0 && <label>/</label>}
          <label>{it.label ?? it}</label>
        </row>
      ))}
    </row>
  );
}

export function Empty(props) {
  return (
    <column id={props.id} padding={16} align="center" justify="center" gap={8}>
      <label fontWeight="semibold">{props.title || "Empty"}</label>
      {props.description && <label fontSize={12}>{props.description}</label>}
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
  const pct = Math.max(0, Math.min(100, Number(props.value || 0)));
  return (
    <panel id={props.id} role="progressbar" value={pct} width={props.width || 200} height={8} radius={4} background={themes.dark.secondary}>
      <panel width={`${pct}%`} height={8} radius={4} background={themes.dark.primary} />
    </panel>
  );
}

export function Separator(props) {
  return <divider id={props.id} role="separator" />;
}

export function Skeleton(props) {
  return (
    <panel
      id={props.id}
      width={props.width || 120}
      height={props.height || 16}
      radius={4}
      background={themes.dark.secondary}
      opacity={0.55}
      ref={(el) => {
        if (props.animated !== false) {
          queueMicrotask(() => emitMotion(el, {
            trackId: `${props.id || "skeleton"}-shimmer`,
            elementId: props.id || "skeleton",
            channel: "opacity",
            from: 0.35,
            to: 0.9,
            durationMs: 650,
            easing: "ease_in_out",
            repeatCount: props.repeatCount ?? 3,
            autoReverse: true,
          }));
        }
      }}
    />
  );
}

export function Spinner(props) {
  const t = () => themes[props.theme || "dark"] || themes.dark;
  return (
    <row id={props.id} role="status" busy={true} gap={6} align="center">
      <panel
        width={14}
        height={14}
        radius={9999}
        borderColor={t().primary}
        borderWidth={2}
        background={t().secondary}
        ref={(el) => queueMicrotask(() => emitMotion(el, {
          trackId: `${props.id || "spinner"}-pulse`,
          elementId: props.id || "spinner",
          channel: "opacity",
          from: 0.35,
          to: 1.0,
          durationMs: 420,
          easing: "ease_in_out",
          repeatCount: props.repeatCount ?? 3,
          autoReverse: true,
        }))}
      />
      <label fontSize={12} color={t().mutedForeground}>{props.label || "Loading..."}</label>
    </row>
  );
}

export function Typography(props) {
  const sizes = { h1: 24, h2: 20, h3: 16, p: 14, muted: 12 };
  const fs = sizes[props.variant || "p"] || 14;
  return <label id={props.id} fontSize={fs} fontWeight={props.variant?.startsWith("h") ? "bold" : "normal"}>{props.children}</label>;
}

export function Direction(props) {
  return <panel id={props.id} direction={props.dir || "column"}>{props.children}</panel>;
}
