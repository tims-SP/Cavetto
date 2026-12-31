// Spec: docs/product/features/FTR-ECO-003-article-save.md, docs/specs/runtime-and-core.md (CON-FOUNDATION-SLICE, CTR-APP-ECOSYSTEM-ARCH)
import { createSignal } from "solid-js";
import { render, flush as solidFlush } from "../../renderers/solid.js";
import { resetScene, flush } from "../../shared/scene.js";
import { registerMessages, setLocale, t } from "./i18n.ts";

type PendingAction = Record<string, unknown> | null;
type ReceiveMessage = { type: string; value?: unknown; theme?: unknown; locale?: unknown };
type RenderResult = ReturnType<Parameters<typeof render>[0]>;

export type Theme = "dark" | "light";

/** Compare canonically equivalent text without changing provider keys or display names. */
export function searchKey(text: string): string {
  return text.normalize("NFC").toLowerCase();
}

const palettes = {
  dark: {
    name: "dark", ink: "#FAFAFA", muted: "#ADAEB5", soft: "#96969E", paper: "#0B0B0D",
    surface: "#111113", group: "#202023", line: "#2C2C30", tint: "#28282C",
    hover: "#333337", pressed: "#3D3D41", primaryHover: "#DEDEE2", primaryPressed: "#B7B7BA",
    bad: "#FF9B9B", good: "#55D8AA", warn: "#F8BE60",
  },
  light: {
    name: "light", ink: "#18181B", muted: "#53535A", soft: "#74747E", paper: "#FFFFFF",
    surface: "#FFFFFF", group: "#F4F4F5", line: "#E2E2E6", tint: "#EEEEF0",
    hover: "#E4E4E7", pressed: "#D2D2D6", primaryHover: "#333337", primaryPressed: "#44444A",
    bad: "#991B1B", good: "#087657", warn: "#99550B",
  },
} as const;

// Every provider owns a separate realm. A theme change must repaint existing
// controls without recreating a reader, losing a draft or changing the request.
const [currentTheme, setCurrentTheme] = createSignal<Theme>("dark");
export function theme() {
  return palettes[currentTheme()];
}

// The host applies these fills directly to the press target while the pointer
// is down. Neither a JS round trip nor a second Scene revision is needed.
export function interaction(primary = false) {
  const palette = theme();
  return {
    hover: { background: primary ? palette.primaryHover : palette.hover },
    pressed: { background: primary ? palette.primaryPressed : palette.pressed },
  };
}

function applyTheme(value: unknown) {
  if (value === "dark" || value === "light") setCurrentTheme(value);
}

declare global {
  var __cavettoReceive: ((message: ReceiveMessage) => string) | undefined;
  var __cavettoTick: (() => unknown) | undefined;
}

export function start<T>(
  initial: T,
  view: (
    state: () => T,
    request: (action: string, data?: Record<string, unknown>) => void,
  ) => RenderResult,
) {
  const [state, setState] = createSignal<T>(initial as Exclude<T, Function>);
  let pending: PendingAction = null;
  const request = (action: string, data?: Record<string, unknown>) => {
    pending = { action, ...data };
  };
  globalThis.__cavettoReceive = (message: ReceiveMessage) => {
    if (message.type === "appearance") {
      applyTheme(message.theme);
      setLocale(message.locale);
      return "null";
    }
    if (message.type === "state") {
      const next = message.value as {
        theme?: unknown;
        locale?: unknown;
        workspace?: { theme?: unknown; locale?: unknown };
      } | undefined;
      applyTheme(next?.workspace?.theme ?? next?.theme);
      setLocale(next?.locale ?? next?.workspace?.locale);
      setState(message.value as Exclude<T, Function>);
      return "null";
    }
    if (message.type !== "drain") throw Error("Invalid message");
    const action = pending;
    pending = null;
    return JSON.stringify(action) ?? "null";
  };
  globalThis.__cavettoTick = () => {
    solidFlush();
    flush();
  };
  render(() => view(state, request), resetScene());
  flush();
}

export function Heading(props: { id?: string; level?: 1 | 2 | 3; children?: unknown }) {
  const content = () => {
    const child = props.children;
    return typeof child === "string" ? t(child) : child;
  };
  return (
    <label id={props.id} role="heading" color={theme().ink} fontWeight="bold"
      fontSize={props.level === 3 ? 15 : props.level === 2 ? 18 : 23}>
      {content()}
    </label>
  );
}

export function Action(props: {
  id?: string;
  onClick?: () => void;
  primary?: boolean;
  quiet?: boolean;
  compact?: boolean;
  fullWidth?: boolean;
  rail?: boolean;
  disabled?: boolean;
  danger?: boolean;
  children?: unknown;
}) {
  const disabled = () => !!props.disabled || !props.onClick;
  const foreground = () => disabled() ? theme().soft
    : props.danger ? theme().bad : props.primary ? theme().paper : theme().ink;
  const background = () => disabled() ? theme().group
    : props.primary ? theme().ink : props.quiet ? theme().surface : theme().tint;
  const content = () => {
    const child = props.children;
    return typeof child === "string" ? t(child) : child;
  };
  return (
    <button id={props.id} role="button" theme={theme().name} disabled={disabled()}
      width={props.fullWidth ? "full" : undefined} minWidth={props.fullWidth ? 0 : undefined}
      name={typeof props.children === "string" ? t(props.children) : undefined}
      onClick={disabled() ? undefined : props.onClick}
      background={background()} color={foreground()} radius={8} padding={props.rail ? 4 : props.compact ? 6 : 9}
      stateRecipes={disabled() ? undefined : interaction(props.primary)}>
      <label width={props.fullWidth ? "full" : undefined} minWidth={props.fullWidth ? 0 : undefined}
        flexShrink={props.fullWidth ? 1 : undefined} color={foreground()}
        fontSize={props.rail ? 12 : props.compact ? 13 : 14}>{content()}</label>
    </button>
  );
}

export const applications = [
  { id: "reader", label: "Reader" },
  { id: "board", label: "Board" },
  { id: "files", label: "Files" },
  { id: "images", label: "Images" },
  { id: "books", label: "Books" },
  { id: "video", label: "Video" },
] as const;

export interface ShellNavigation {
  selected: string;
  status?: string;
  unavailable?: readonly string[];
  disabled?: readonly string[];
  failed?: readonly string[];
}

export interface DestinationProps {
  rail?: boolean;
  name: string;
  label: string;
  state: ShellNavigation;
  request: (action: string, data?: Record<string, unknown>) => void;
}

export function DestinationAction(props: DestinationProps) {
  const operation = () => {
    if (props.state.unavailable?.includes(props.name)) return "install_bundled";
    if (props.state.disabled?.includes(props.name)) return "enable_bundled";
    if (props.state.failed?.includes(props.name)) return "retry_bundled";
    return undefined;
  };
  const label = () => {
    switch (operation()) {
      case "install_bundled": return t("Install {label}", { label: t(props.label) });
      case "enable_bundled": return t("Enable {label}", { label: t(props.label) });
      case "retry_bundled": return t("Retry {label}", { label: t(props.label) });
      default: return t(props.label);
    }
  };
  const activate = () => {
    const method = operation();
    if (method) props.request(method, { app: props.name });
    else props.request(props.name);
  };
  return (
    <Action id={`nav-${props.name}`} primary={props.state.selected === props.name}
      rail={!!props.rail} fullWidth={!!props.rail} onClick={activate}>
      {label()}
    </Action>
  );
}

registerMessages("zh-CN", {
  "Reader": "阅读器",
  "Board": "看板",
  "Files": "文件",
  "Images": "图片",
  "Books": "图书",
  "Video": "视频",
  "Install {label}": "安装{label}",
  "Enable {label}": "启用{label}",
  "Retry {label}": "重试{label}",
});
