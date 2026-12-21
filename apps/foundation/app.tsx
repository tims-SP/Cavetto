// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/product/features/FTR-ECO-003-article-save.md, docs/specs/runtime-and-core.md (CON-FOUNDATION-SLICE, CTR-APP-ECOSYSTEM-ARCH)
import { createSignal } from "solid-js";
import { render, flush as solidFlush } from "../../renderers/solid.js";
import { resetScene, flush } from "../../shared/scene.js";

type PendingAction = Record<string, unknown> | null;
type ReceiveMessage = { type: string; value?: unknown };
type RenderResult = ReturnType<Parameters<typeof render>[0]>;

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
    if (message.type === "state") {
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

export function Heading(props: { children?: unknown }) {
  return <label fontSize={21} fontWeight="bold" color="#193C35">{props.children}</label>;
}

export function Action(props: {
  id?: string;
  onClick?: () => void;
  primary?: boolean;
  children?: unknown;
}) {
  return (
    <button id={props.id} onClick={props.onClick} padding={9} radius={7}
      background={props.primary ? "#145E52" : "#E2EDE8"} color={props.primary ? "#FFFFFF" : "#153F37"}>
      <label color={props.primary ? "#FFFFFF" : "#153F37"} fontSize={14}>{props.children}</label>
    </button>
  );
}
