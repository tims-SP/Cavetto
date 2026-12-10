import { For, Show } from "solid-js";
import { themes, scales } from "../tokens.js";

function OverlaySurface(props) {
  return (
    <Show when={props.open}>
      <overlay_scope
        id={props.id}
        overlayScope={props.scope}
        modal={!!props.modal}
        open={true}
        anchorRef={props.anchorRef}
        onDismiss={() => props.onOpenChange?.(false)}
      >
        {props.children}
      </overlay_scope>
    </Show>
  );
}

export function Dialog(props) {
  return (
    <column id={props.id ? `${props.id}-root` : undefined}>
      {props.trigger}
      <OverlaySurface id={props.id} scope="modal" modal={true} open={props.open} onOpenChange={props.onOpenChange}>
        <column gap={8} padding={8}>
          <Show when={props.title}>
            <label fontSize={16} fontWeight="bold">{props.title}</label>
          </Show>
          <Show when={props.description}>
            <label fontSize={12} color={themes.dark.mutedForeground}>{props.description}</label>
          </Show>
          {props.children}
        </column>
      </OverlaySurface>
    </column>
  );
}

export function AlertDialog(props) {
  return <Dialog {...props} id={props.id || "alert-dialog"} />;
}

export function Popover(props) {
  return (
    <column>
      {props.trigger}
      <OverlaySurface id={props.id} scope="popover" anchorRef={props.anchorRef} open={props.open} onOpenChange={props.onOpenChange}>
        {props.children}
      </OverlaySurface>
    </column>
  );
}

export function Tooltip(props) {
  return (
    <column>
      {props.children}
      <OverlaySurface id={props.id} scope="tooltip" anchorRef={props.anchorRef} open={props.open} onOpenChange={props.onOpenChange}>
        <label fontSize={11}>{props.content}</label>
      </OverlaySurface>
    </column>
  );
}

export function DropdownMenu(props) {
  const items = () => props.items || [];
  return (
    <column>
      {props.trigger}
      <OverlaySurface id={props.id} scope="menu" anchorRef={props.anchorRef} open={props.open} onOpenChange={props.onOpenChange}>
        <column gap={4}>
          <For each={items()}>
            {(it) => (
              <button variant="ghost" size="sm" onClick={() => { it.onSelect?.(); props.onOpenChange?.(false); }}>
                {it.label}
              </button>
            )}
          </For>
          {props.children}
        </column>
      </OverlaySurface>
    </column>
  );
}

export function ContextMenu(props) {
  return <DropdownMenu {...props} />;
}

export function HoverCard(props) {
  return <Popover {...props} />;
}

export function Sheet(props) {
  return (
    <OverlaySurface id={props.id} scope="sheet" modal={true} open={props.open} onOpenChange={props.onOpenChange}>
      <column gap={8} width={320}>{props.children}</column>
    </OverlaySurface>
  );
}

export function Drawer(props) {
  return (
    <OverlaySurface id={props.id} scope="drawer" modal={true} open={props.open} onOpenChange={props.onOpenChange}>
      <column gap={8} width={320}>{props.children}</column>
    </OverlaySurface>
  );
}

export function Toast(props) {
  return (
    <Show when={props.open !== false}>
      <overlay_scope id={props.id} overlayScope="toast" modal={false} open={true}>
        <row gap={8} padding={8} radius={scales.radius.md} background={themes.dark.card} borderColor={themes.dark.border} borderWidth={1}>
          <column gap={2}>
            <Show when={props.title}>
              <label fontWeight="semibold">{props.title}</label>
            </Show>
            <Show when={props.description}>
              <label fontSize={12}>{props.description}</label>
            </Show>
          </column>
          {props.action}
        </row>
      </overlay_scope>
    </Show>
  );
}
