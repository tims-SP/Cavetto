// Spec: docs/product/features/FTR-ECO-003-article-save.md, docs/specs/runtime-and-core.md (CON-FOUNDATION-SLICE, CTR-APP-ECOSYSTEM-ARCH)
import { createSignal, Show } from "solid-js";
import { render, flush as solidFlush } from "../../renderers/solid.js";
import { resetScene, flush, isCurrentEvent } from "../../shared/scene.js";

type PendingAction = Record<string, unknown> | null;
type ReceiveMessage = { type: string; value?: unknown; theme?: unknown };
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
    // Only the one action awaiting this realm's next drain is visible here.
    hasPending: (action: string) => boolean,
  ) => RenderResult,
  handlers: Readonly<Record<string, (value: unknown) => unknown>> = {},
) {
  const [state, setState] = createSignal<T>(initial as Exclude<T, Function>);
  let pending: PendingAction = null;
  const request = (action: string, data?: Record<string, unknown>) => {
    pending = { action, ...data };
  };
  globalThis.__cavettoReceive = (message: ReceiveMessage) => {
    if (message.type === "appearance") {
      applyTheme(message.theme);
      return "null";
    }
    if (message.type === "state") {
      const next = message.value as { theme?: unknown; workspace?: { theme?: unknown } } | undefined;
      applyTheme(next?.workspace?.theme ?? next?.theme);
      setState(message.value as Exclude<T, Function>);
      return "null";
    }
    if (message.type !== "drain") {
      const handler = Object.hasOwn(handlers, message.type) ? handlers[message.type] : undefined;
      if (!handler) throw Error("Invalid message");
      return JSON.stringify(handler(message.value)) ?? "null";
    }
    const action = pending;
    pending = null;
    return JSON.stringify(action) ?? "null";
  };
  globalThis.__cavettoTick = () => {
    solidFlush();
    flush();
  };
  render(() => view(state, request, action => pending?.action === action), resetScene());
  flush();
}

export function Heading(props: { id?: string; level?: 1 | 2 | 3; children?: unknown }) {
  return (
    <label id={props.id} role="heading" color={theme().ink} fontWeight="bold"
      fontSize={props.level === 3 ? 15 : props.level === 2 ? 18 : 23}>
      {props.children}
    </label>
  );
}

export function Action(props: {
  id?: string;
  onClick?: ((event: unknown) => void) | undefined;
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
  return (
    <button id={props.id} role="button" theme={theme().name} disabled={disabled()}
      width={props.fullWidth ? "full" : undefined} minWidth={props.fullWidth ? 0 : undefined}
      name={typeof props.children === "string" ? props.children : undefined}
      onClick={disabled() ? undefined : props.onClick}
      background={background()} color={foreground()} radius={8} padding={props.rail ? 4 : props.compact ? 6 : 9}
      stateRecipes={disabled() ? undefined : interaction(props.primary)}>
      <label width={props.fullWidth ? "full" : undefined} minWidth={props.fullWidth ? 0 : undefined}
        flexShrink={props.fullWidth ? 1 : undefined} color={foreground()}
        fontSize={props.rail ? 12 : props.compact ? 13 : 14}>{props.children}</label>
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

// A workspace press belongs to the pane that showed it. Other apps may
// need to capture the displayed item or fragment before flushing state.
export function WorkspaceAction(props: Parameters<typeof Action>[0]) {
  const activate = (event: unknown) => {
    const click = props.onClick;
    solidFlush();
    if (isCurrentEvent(event)) click?.(event);
  };
  return <Action {...props} onClick={props.onClick && activate} />;
}

export function DestinationAction(props: DestinationProps) {
  const operation = () => {
    if (props.state.unavailable?.includes(props.name)) return "install_bundled";
    if (props.state.disabled?.includes(props.name)) return "enable_bundled";
    if (props.state.failed?.includes(props.name)) return "retry_bundled";
    return "open";
  };
  // Keep the surrounding navigation and indicator mounted. A press belongs
  // to the operation shown when it began, even if the same app changes state.
  return (
    <Show when={operation()} keyed>
      {method => {
        const activate = () => {
          if (method !== operation()) return;
          if (method === "open") props.request(props.name);
          else props.request(method, { app: props.name });
        };
        const prefix = method === "install_bundled" ? "Install " : method === "enable_bundled" ? "Enable "
          : method === "retry_bundled" ? "Retry " : "";
        return (
          <WorkspaceAction id={`nav-${props.name}`} primary={props.state.selected === props.name}
            rail={!!props.rail} fullWidth={!!props.rail} onClick={activate}>
            {prefix + props.label}
          </WorkspaceAction>
        );
      }}
    </Show>
  );
}
