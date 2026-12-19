import { createMemo, createSignal, For, Show } from "solid-js";
import type { Element } from "solid-js";
import { themes } from "../tokens.js";

interface CollapsibleProps {
  id?: string | undefined;
  title?: unknown;
  open?: boolean | undefined;
  onOpenChange?: ((open: boolean) => void) | undefined;
  children?: Element;
}

interface AccordionItem {
  title: unknown;
  value: string;
  content: Element;
}

interface AccordionProps {
  id?: string | undefined;
  items?: AccordionItem[] | undefined;
  defaultValue?: string | undefined;
}

interface TabItem {
  label: unknown;
  value: string;
  content?: unknown;
}

interface TabsProps {
  id?: string | undefined;
  items?: TabItem[] | undefined;
  value?: string | undefined;
  onValueChange?: ((value: string) => void) | undefined;
}

type SelectOption = string | { label: string; value: string };

function optionValue(option: SelectOption): string {
  return typeof option === "string" ? option : option.value;
}

function optionLabel(option: SelectOption): string {
  return typeof option === "string" ? option : option.label;
}

interface SelectProps {
  id?: string | undefined;
  options?: SelectOption[] | undefined;
  value?: string | undefined;
  placeholder?: string | undefined;
  onValueChange?: ((value: string) => void) | undefined;
  onChange?: ((value: string) => void) | undefined;
}

interface CommandItem {
  label: string;
  onSelect?: (() => unknown) | undefined;
}

interface CommandProps {
  id?: string | undefined;
  items?: CommandItem[] | undefined;
  placeholder?: string | undefined;
}

interface MenuItem {
  label: unknown;
  onSelect?: (() => unknown) | undefined;
}

interface MenubarProps {
  id?: string | undefined;
  menus?: MenuItem[] | undefined;
}

interface NavigationItem {
  label: unknown;
  href?: string;
}

interface NavigationMenuProps {
  id?: string | undefined;
  items?: NavigationItem[] | undefined;
  onNavigate?: ((href?: string) => void) | undefined;
}

/** UI Kit primitive for the `Collapsible` component. */
export function Collapsible(props: CollapsibleProps) {
  const [internalOpen, setInternalOpen] = createSignal(false);
  const isOpen = (): boolean => props.open ?? internalOpen();
  const toggle = () => {
    const next = !isOpen();
    setInternalOpen(next);
    props.onOpenChange?.(next);
  };
  return (
    <column id={props.id} gap={4}>
      <button variant="ghost" onClick={toggle}>{props.title || "Toggle"}</button>
      <Show when={isOpen() === true}>{props.children}</Show>
    </column>
  );
}

/** UI Kit primitive for the `Accordion` component. */
export function Accordion(props: AccordionProps) {
  const items = () => props.items || [];
  const [openKey, setOpenKey] = createSignal(props.defaultValue || null);
  return (
    <column id={props.id} gap={4}>
      <For each={items()}>
        {(it: AccordionItem) => (
          <Collapsible
            title={it.title}
            open={openKey() === it.value}
            onOpenChange={(next: boolean) => setOpenKey(next ? it.value : null)}
          >
            {it.content}
          </Collapsible>
        )}
      </For>
    </column>
  );
}

/** UI Kit primitive for the `Tabs` component. */
export function Tabs(props: TabsProps) {
  const items = () => props.items || [];
  const active = () => props.value ?? items()[0]?.value;
  return (
    <column id={props.id} gap={6}>
      <row role="tablist" gap={4}>
        <For each={items()}>
          {(it: TabItem) => (
            <button
              role="tab"
              selected={active() === it.value}
              background={active() === it.value ? themes.dark.primary : themes.dark.secondary}
              color={active() === it.value ? themes.dark.primaryForeground : themes.dark.secondaryForeground}
              onClick={() => props.onValueChange?.(it.value)}
            >
              {it.label}
            </button>
          )}
        </For>
      </row>
      {items().find((it) => it.value === active())?.content}
    </column>
  );
}

/** UI Kit primitive for the `Select` component. */
export function Select(props: SelectProps) {
  const [open, setOpen] = createSignal(false);
  const options = () => props.options || [];
  const currentLabel = () => { const current = options().find((o) => optionValue(o) === props.value); return current !== undefined ? optionLabel(current) : (props.placeholder || "Select..."); };
  return (
    <column id={props.id} gap={2}>
      <button id={props.id ? `${props.id}-trigger` : undefined} onClick={() => setOpen((o) => !o)}>
        {currentLabel()}
      </button>
      <Show when={open()}>
        <overlay_scope overlayScope="menu" anchorRef={props.id ? `${props.id}-trigger` : undefined} open={true} onDismiss={() => setOpen(false)}>
          <column gap={2}>
            <For each={options()}>
              {(opt: SelectOption) => (
                <button variant="ghost" onClick={() => { const value = optionValue(opt); props.onValueChange?.(value); props.onChange?.(value); setOpen(false); }}>
                  {optionLabel(opt)}
                </button>
              )}
            </For>
          </column>
        </overlay_scope>
      </Show>
    </column>
  );
}

/** UI Kit primitive for the `Combobox` component. */
export function Combobox(props: SelectProps) {
  const [query, setQuery] = createSignal("");
  const filtered = createMemo(() => {
    const q = query().toLowerCase();
    return (props.options || []).filter((o: SelectOption) => optionLabel(o).toLowerCase().includes(q));
  });
  return (
    <column id={props.id} gap={4}>
      <input value={query()} placeholder={props.placeholder || "Filter..."} onInput={(ev: { value?: string; text?: string }) => setQuery(ev.value ?? ev.text ?? "")} />
      <Select {...props} id={props.id ? `${props.id}-select` : undefined} options={filtered()} />
    </column>
  );
}

/** UI Kit primitive for the `Command` component. */
export function Command(props: CommandProps) {
  const [search, setSearch] = createSignal("");
  const items = createMemo(() => {
    const q = search().toLowerCase();
    return (props.items || []).filter((it: CommandItem) => it.label.toLowerCase().includes(q));
  });
  return (
    <column id={props.id} role="listbox" gap={6} borderColor={themes.dark.border} borderWidth={1} radius={8} padding={8}>
      <input value={search()} placeholder={props.placeholder || "Type a command..."} onInput={(ev: { value?: string; text?: string }) => setSearch(ev.value ?? ev.text ?? "")} />
      <scroll maxHeight={180}>
        <For each={items()}>
          {(it: CommandItem) => (
            <button variant="ghost" onClick={() => it.onSelect?.()}>{it.label}</button>
          )}
        </For>
      </scroll>
    </column>
  );
}

/** UI Kit primitive for the `Menubar` component. */
export function Menubar(props: MenubarProps) {
  const menus = () => props.menus || [];
  return (
    <row id={props.id} role="menubar" gap={6}>
      <For each={menus()}>
        {(m: MenuItem) => <button variant="ghost" size="sm" onClick={m.onSelect}>{m.label}</button>}
      </For>
    </row>
  );
}

/** UI Kit primitive for the `NavigationMenu` component. */
export function NavigationMenu(props: NavigationMenuProps) {
  const items = () => props.items || [];
  return (
    <row id={props.id} role="navigation" gap={8}>
      <For each={items()}>
        {(it: NavigationItem) => <button variant="ghost" size="sm" onClick={() => props.onNavigate?.(it.href)}>{it.label}</button>}
      </For>
    </row>
  );
}
