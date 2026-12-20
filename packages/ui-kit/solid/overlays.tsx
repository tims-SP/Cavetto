import { For, Show } from "solid-js";
import { resolveTheme, scales } from "../tokens.js";
import { Button } from "./base.jsx";

interface DismissProps {
  theme?: string | undefined;
  dismissOnEscape?: boolean | undefined;
  dismissOnOutside?: boolean | undefined;
}

interface OverlaySurfaceProps extends DismissProps {
  role?: string | undefined;
  name?: string | undefined;
  description?: string | undefined;
  id?: string | undefined;
  scope: string;
  modal?: boolean | undefined;
  open?: boolean | undefined;
  anchorRef?: unknown;
  onOpenChange?: ((open: boolean) => void) | undefined;
  children?: unknown;
}

interface OverlayControlProps extends DismissProps {
  id?: string | undefined;
  open?: boolean | undefined;
  onOpenChange?: ((open: boolean) => void) | undefined;
  children?: unknown;
}

interface DialogProps extends OverlayControlProps {
  name?: string | undefined;
  role?: "dialog" | "alertdialog" | undefined;
  trigger?: unknown;
  title?: unknown;
  description?: unknown;
}

interface PopoverProps extends OverlayControlProps {
  trigger?: unknown;
  anchorRef?: unknown;
}

interface TooltipProps extends OverlayControlProps {
  anchorRef?: unknown;
  content?: unknown;
}

interface MenuItem {
  id?: string | undefined;
  disabled?: boolean | undefined;
  label: string;
  onSelect?: (() => unknown) | undefined;
}

interface DropdownMenuProps extends PopoverProps {
  role?: "menu" | "listbox";
  items?: MenuItem[] | undefined;
}

interface ToastProps {
  theme?: string | undefined;
  id?: string | undefined;
  open?: boolean | undefined;
  title?: unknown;
  description?: unknown;
  action?: unknown;
}

function OverlaySurface(props: OverlaySurfaceProps) {
  const colors = () => resolveTheme(props.theme);
  return (
    <Show when={props.open}>
      <overlay_scope
        id={props.id}
        overlayScope={props.scope}
        role={props.role}
        theme={props.theme}
        background={colors().popover}
        color={colors().popoverForeground}
        borderColor={colors().border}
        borderWidth={1}
        radius={scales.radius.lg}
        name={props.name}
        description={props.description}
        dismissOnEscape={props.dismissOnEscape}
        dismissOnOutside={props.dismissOnOutside}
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

/** UI Kit primitive for the `Dialog` component. */
export function Dialog(props: DialogProps) {
  return (
    <column id={props.id ? `${props.id}-root` : undefined}>
      {props.trigger}
      <OverlaySurface
        id={props.id} theme={props.theme} scope="modal" modal={true}
        role={props.role ?? "dialog"}
        name={props.name ?? (typeof props.title === "string" ? props.title : undefined)}
        description={typeof props.description === "string" ? props.description : undefined}
        open={props.open} onOpenChange={props.onOpenChange}
        dismissOnEscape={props.dismissOnEscape} dismissOnOutside={props.dismissOnOutside}
      >
        <column gap={12} padding={16}>
          <Show when={props.title}>
            <label fontSize={16} fontWeight="bold">{props.title}</label>
          </Show>
          <Show when={props.description}>
            <label fontSize={12} color={resolveTheme(props.theme).mutedForeground}>{props.description}</label>
          </Show>
          {props.children}
        </column>
      </OverlaySurface>
    </column>
  );
}

/** UI Kit primitive for the `AlertDialog` component. */
export function AlertDialog(props: DialogProps) {
  return <Dialog {...props} role="alertdialog" id={props.id || "alert-dialog"}
    dismissOnOutside={props.dismissOnOutside ?? false} />;
}

/** UI Kit primitive for the `Popover` component. */
export function Popover(props: PopoverProps) {
  return (
    <column>
      {props.trigger}
      <OverlaySurface
        id={props.id} theme={props.theme} scope="popover" anchorRef={props.anchorRef}
        open={props.open} onOpenChange={props.onOpenChange}
        dismissOnEscape={props.dismissOnEscape} dismissOnOutside={props.dismissOnOutside}
      >
        <column padding={12} gap={8}>{props.children}</column>
      </OverlaySurface>
    </column>
  );
}

/** UI Kit primitive for the `Tooltip` component. */
export function Tooltip(props: TooltipProps) {
  return (
    <column>
      {props.children}
      <OverlaySurface
        id={props.id} theme={props.theme} scope="tooltip" anchorRef={props.anchorRef}
        open={props.open} onOpenChange={props.onOpenChange}
        dismissOnEscape={props.dismissOnEscape} dismissOnOutside={props.dismissOnOutside}
      >
        <column padding={6}>
          <label fontSize={11}>{props.content}</label>
        </column>
      </OverlaySurface>
    </column>
  );
}

/** UI Kit primitive for the `DropdownMenu` component. */
export function DropdownMenu(props: DropdownMenuProps) {
  const items = () => props.items || [];
  return (
    <column>
      {props.trigger}
      <OverlaySurface
        id={props.id} theme={props.theme} scope="menu" anchorRef={props.anchorRef}
        role={props.role ?? "menu"}
        open={props.open} onOpenChange={props.onOpenChange}
        dismissOnEscape={props.dismissOnEscape} dismissOnOutside={props.dismissOnOutside}
      >
        <column gap={4} padding={6}>
          <For each={items()}>
            {(it: MenuItem) => (
              <Button
                id={it.id}
                role="menuitem"
                label={it.label}
                disabled={!!it.disabled}
                variant="ghost"
                theme={props.theme}
                onClick={() => {
                  if (it.disabled) return;
                  it.onSelect?.();
                  props.onOpenChange?.(false);
                }}
              >
                {it.label}
              </Button>
            )}
          </For>
          {props.children}
        </column>
      </OverlaySurface>
    </column>
  );
}

/** UI Kit primitive for the `ContextMenu` component. */
export function ContextMenu(props: DropdownMenuProps) {
  return <DropdownMenu {...props} />;
}

/** UI Kit primitive for the `HoverCard` component. */
export function HoverCard(props: PopoverProps) {
  return <Popover {...props} />;
}

/** UI Kit primitive for the `Sheet` component. */
export function Sheet(props: OverlayControlProps) {
  return (
    <OverlaySurface
      id={props.id} theme={props.theme} scope="sheet" modal={true}
      open={props.open} onOpenChange={props.onOpenChange}
      dismissOnEscape={props.dismissOnEscape} dismissOnOutside={props.dismissOnOutside}
    >
      <column gap={8} width={320} maxWidth="full">{props.children}</column>
    </OverlaySurface>
  );
}

/** UI Kit primitive for the `Drawer` component. */
export function Drawer(props: OverlayControlProps) {
  return (
    <OverlaySurface
      id={props.id} theme={props.theme} scope="drawer" modal={true}
      open={props.open} onOpenChange={props.onOpenChange}
      dismissOnEscape={props.dismissOnEscape} dismissOnOutside={props.dismissOnOutside}
    >
      <column gap={8} width={320} maxWidth="full">{props.children}</column>
    </OverlaySurface>
  );
}

/** UI Kit primitive for the `Toast` component. */
export function Toast(props: ToastProps) {
  const colors = () => resolveTheme(props.theme);
  return (
    <Show when={props.open !== false}>
      <overlay_scope id={props.id} overlayScope="toast" modal={false} open={true}>
        <row gap={8} padding={8} radius={scales.radius.md} background={colors().card} color={colors().cardForeground} borderColor={colors().border} borderWidth={1}>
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
