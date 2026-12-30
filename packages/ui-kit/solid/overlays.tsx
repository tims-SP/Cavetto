import { type Element, For, Show } from "solid-js";
import { resolveTheme, scales } from "../tokens.js";
import { Button } from "./base.jsx";
import { liveChoice } from "./control";

interface DismissProps {
  theme?: string | undefined;
  dismissOnEscape?: boolean | undefined;
  dismissOnOutside?: boolean | undefined;
}

interface OverlaySurfaceProps extends DismissProps {
  dragToDismiss?: boolean | undefined;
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

interface PanelProps extends OverlayControlProps {
  /** Same-root opener for focus restoration when the panel unmounts. */
  anchorRef?: string | number | undefined;
  name?: string | undefined;
  description?: string | undefined;
}

interface DrawerProps extends PanelProps {
  /** Allow horizontal panel drags and the handle. Defaults off if Escape or outside dismissal is disabled. */
  dismissOnDrag?: boolean | undefined;
  /** Visible and accessible label for the two-position handle. */
  dragLabel?: string | undefined;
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
  const dismiss = liveChoice(() => props.open ? props.onOpenChange : undefined);
  const colors = () => resolveTheme(props.theme);
  return (
    <Show when={props.open}>
      <overlay_scope
        id={props.id}
        overlayScope={props.scope}
        data-drawer-drag={props.dragToDismiss}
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
        onDismiss={(event: unknown) => dismiss(event)?.(false)}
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
  const dismiss = liveChoice(() => props.open ? props.onOpenChange : undefined);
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
          {/* Action IDs belong to one panel. Keep anonymous panels mounted across item updates. */}
          <Show when={props.id || true} keyed>
            {_owner => <For each={items()} keyed={item => item.id ?? item}>
              {item => {
                const current = liveChoice(item);
                function select(event: unknown) {
                  const option = current(event);
                  if (!option || option.disabled) return;
                  // The original owner may dismiss even after its item is
                  // removed. Never close a replacement via a shared handler.
                  const owner = props.id;
                  const onOpenChange = props.onOpenChange;
                  option.onSelect?.();
                  if (!onOpenChange) return;
                  const active = dismiss();
                  if (active && (owner === props.id || active !== onOpenChange)) onOpenChange(false);
                }
                return <Button
                  id={item().id}
                  role={props.role === "listbox" ? "option" : "menuitem"}
                  label={item().label}
                  disabled={!!item().disabled}
                  variant="ghost"
                  theme={props.theme}
                  onClick={select}
                >
                  {item().label}
                </Button>;
              }}
            </For>}
          </Show>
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

/** A controlled modal sheet. Rune restores focus to the opener on dismissal. */
export function Sheet(props: Readonly<PanelProps>): Element {
  return (
    <OverlaySurface
      id={props.id} theme={props.theme} scope="sheet" modal={true}
      role="dialog" name={props.name} description={props.description} anchorRef={props.anchorRef}
      open={props.open} onOpenChange={props.onOpenChange}
      dismissOnEscape={props.dismissOnEscape} dismissOnOutside={props.dismissOnOutside}
    >
      <column gap={8} width={320} maxWidth="full">{props.children}</column>
    </OverlaySurface>
  );
}

/**
 * A controlled side panel. Drag the panel to the left or use the handle
 * (midpoint or Home). The owner confirms a close request by changing open.
 */
export function Drawer(props: Readonly<DrawerProps>): Element {
  const draggable = () => !!props.onOpenChange && (props.dismissOnDrag
    ?? (props.dismissOnOutside !== false && props.dismissOnEscape !== false));
  const label = () => props.dragLabel?.trim() || "Slide left to close";
  // The host slider owns capture, snapping and cancellation. Only a committed
  // change to the closed stop may dismiss. Never listen at the screen edge.
  const fromHandle = liveChoice(() => props.open && draggable() ? props.onOpenChange : undefined);
  function commit(event: { value?: unknown }): void {
    if (event.value === 0) fromHandle(event)?.(false);
  }
  return (
    <OverlaySurface
      id={props.id} theme={props.theme} scope="drawer" modal={true}
      dragToDismiss={draggable()}
      role="dialog" name={props.name} description={props.description} anchorRef={props.anchorRef}
      open={props.open} onOpenChange={props.onOpenChange}
      dismissOnEscape={props.dismissOnEscape} dismissOnOutside={props.dismissOnOutside}
    >
      <column gap={8} width={320} maxWidth="full">
        {props.children}
        <Show when={draggable()}>
          <column padding={24} align="center">
            <label color={resolveTheme(props.theme).popoverForeground}>{label()}</label>
            <row id={props.id ? `${props.id}-handle` : undefined} role="slider"
              name={label()} theme={props.theme} color={resolveTheme(props.theme).primary}
              min={0} max={1} step={1} value={1} width="full" height={48}
              align="center" onChange={commit} />
          </column>
        </Show>
      </column>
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
