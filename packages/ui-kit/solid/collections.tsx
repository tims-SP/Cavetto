import { createEffect, createMemo, createSignal, createUniqueId, For, mapArray, Show } from "solid-js";
import { choiceName, contentName, controlName, liveChoice } from "./control";
import type { Element } from "solid-js";
import { themes } from "../tokens.js";
import { Button } from "./base.jsx";
import { Input } from "./inputs.jsx";
import { DropdownMenu } from "./overlays.jsx";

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
  /** Accessible name for an icon or other custom label. */
  name?: string | undefined;
  value: string;
  disabled?: boolean | undefined;
  content?: unknown;
}

interface TabsProps {
  id?: string | undefined;
  name?: string | undefined;
  theme?: string | undefined;
  items?: TabItem[] | undefined;
  value?: string | undefined;
  onValueChange?: ((value: string) => void) | undefined;
}

type SelectOption = string | { label: string; value: string; disabled?: boolean | undefined };

function optionDisabled(option: SelectOption): boolean {
  return typeof option !== "string" && !!option.disabled;
}

function optionValue(option: SelectOption): string {
  return typeof option === "string" ? option : option.value;
}

function optionLabel(option: SelectOption): string {
  return typeof option === "string" ? option : option.label;
}

interface SelectProps {
  id?: string | undefined;
  name?: string | undefined;
  theme?: string | undefined;
  disabled?: boolean | undefined;
  options?: SelectOption[] | undefined;
  value?: string | undefined;
  placeholder?: string | undefined;
  onValueChange?: ((value: string) => void) | undefined;
  onChange?: ((value: string) => void) | undefined;
}

interface CommandItem {
  label: string;
  disabled?: boolean | undefined;
  onSelect?: (() => unknown) | undefined;
}

interface CommandRow { item: CommandItem; }

interface CommandProps {
  id?: string | undefined;
  items?: CommandItem[] | undefined;
  placeholder?: string | undefined;
  /** Prefer the search field when a containing dialog opens. */
  autoFocus?: boolean | undefined;
  /** The owner may close its dialog; inline commands clear the search. */
  onCancel?: (() => void) | undefined;
}

interface MenuItem {
  label: unknown;
  onSelect?: (() => unknown) | undefined;
}

interface MenubarProps {
  id?: string | undefined;
  name?: string | undefined;
  menus?: MenuItem[] | undefined;
}

interface NavigationItem {
  label: unknown;
  href?: string;
}

interface NavigationMenuProps {
  id?: string | undefined;
  name?: string | undefined;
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
      <button variant="ghost" expanded={isOpen()} onClick={toggle}>{props.title || "Toggle"}</button>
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
  const readOnly = () => props.value !== undefined && !props.onValueChange;
  // The JSX getter can create live panel nodes. Evaluate it under this
  // component's owner, once per options change, never inside a click callback.
  const items = createMemo(() => props.items ?? []);
  // Read each label once for both rendering and the accessible name.
  // Rich labels can create live nodes and need their own reactive owner.
  const labels = mapArray(items, item => createMemo(() => item.label));
  const names = createMemo(() => {
    const list = items();
    const text = labels();
    const raw = list.map((item, index) => {
      if (item.name?.trim()) return item.name;
      const label = text[index]!();
      if (typeof label === "number") return String(label);
      if (label != null && typeof label !== "string") return undefined;
      return choiceName(label ?? "", item.value, index, list.length);
    });
    const { seen, duplicates } = repeatedLabels(raw, name => name ?? "");
    return raw.map((name, index) => name !== undefined && duplicates.has(name.trim())
      ? positionedName(name.trim(), index, list.length, seen)
      : name);
  });
  const [local, setLocal] = createSignal<string | undefined>(previous => {
    if (props.value !== undefined) return undefined;
    const options = items();
    return options.find(it => !it.disabled && it.value === previous)?.value
      ?? options.find(it => !it.disabled)?.value;
  });
  const active = () => props.value ?? local();
  return (
    <column id={props.id} gap={6}>
      <row role="tablist" name={props.name} gap={4} flexWrap={true}>
        <For each={items()} keyed={item => item.value}>
          {(item, index) => {
            const current = liveChoice(item);
            function select() {
              const tab = current();
              if (!tab || tab.disabled || readOnly() || active() === tab.value) return;
              if (props.value === undefined) setLocal(tab.value);
              props.onValueChange?.(tab.value);
            }
            return <Button role="tab" name={names()[index()]} theme={props.theme} size="sm" disabled={readOnly() || item().disabled}
              id={props.id ? `${props.id}-${item().value}` : undefined}
              selected={active() === item().value} variant={active() === item().value ? "default" : "secondary"}
              onClick={select}>
              {labels()[index()]!()}
            </Button>;
          }}
        </For>
      </row>
      {items().find((it) => it.value === active())?.content}
    </column>
  );
}

function repeatedLabels<T>(items: readonly T[], read: (item: T) => string) {
  const seen = new Set<string>();
  const duplicates = new Set<string>();
  for (const item of items) {
    const label = read(item).trim();
    if (seen.has(label)) duplicates.add(label);
    else seen.add(label);
  }
  return { seen, duplicates };
}

function positionedName(label: string, index: number, count: number, seen: ReadonlySet<string>) {
  const position = `${index + 1} of ${count}`;
  let name = label.trim() ? `${label}, ${position}` : position;
  // Positions are unique, but a literal label may already use the generated name.
  while (seen.has(name.trim())) name = "Option " + name;
  return name;
}

function selectDisabled(props: SelectProps) {
  return !!props.disabled || (props.value !== undefined && !props.onValueChange && !props.onChange);
}

/** UI Kit primitive for the `Select` component. */
export function Select(props: SelectProps) {
  // Keep the public Select as the owner of its dropdown and options.
  return SelectMenu(props);
}

function SelectMenu(props: SelectProps & { matches?: SelectOption[] }) {
  const [open, setOpen] = createSignal(false);
  const [local, setLocal] = createSignal<string>();
  const fallback = createUniqueId();
  const trigger = () => `${props.id ?? "select-" + fallback}-trigger`;
  const value = () => props.value ?? local();
  const options = () => props.matches ?? props.options ?? [];
  const disabled = () => selectDisabled(props) || options().every(optionDisabled);
  createEffect(disabled, blocked => { if (blocked) setOpen(false); });
  const explicitName = createMemo(() => {
    const name = props.name;
    return name?.trim() ? name : undefined;
  });
  // Keep the trigger and filtered rows in sync by naming each option in the full list.
  const choices = createMemo(() => {
    const list = props.options ?? [];
    const rows = list.map((option, index) => {
      const key = optionValue(option);
      const label = optionLabel(option);
      return { key, label, name: choiceName(label, key, index, list.length) };
    });
    const { seen, duplicates } = repeatedLabels(rows, row => row.name);
    return new Map(rows.map(({ key, label, name }, index) => {
      if (duplicates.has(name.trim())) name = positionedName(name.trim(), index, list.length, seen);
      return [key, { label, name }];
    }));
  });
  const selection = createMemo(() => {
    const selected = value();
    const choice = selected === undefined ? undefined : choices().get(selected);
    if (choice) return choice;
    const label = props.placeholder || "Select…";
    return { label, name: label.trim() ? label : "Select…" };
  });
  function choose(option: SelectOption | undefined) {
    if (option === undefined || !open() || disabled() || optionDisabled(option)) return;
    const next = optionValue(option);
    setOpen(false);
    if (props.value === undefined) setLocal(next);
    props.onValueChange?.(next);
    props.onChange?.(next);
  }
  return (
    <column id={props.id} gap={2}>
      <DropdownMenu id={props.id ? `${props.id}-listbox` : undefined}
        role="listbox" theme={props.theme} anchorRef={trigger()}
        open={open() && !disabled()} onOpenChange={setOpen}
        trigger={
          <Button id={trigger()} theme={props.theme} variant="secondary" name={explicitName() || selection().name}
            description={explicitName() ? selection().name : undefined}
            expanded={open() && !disabled()} disabled={disabled()} onClick={() => setOpen(o => !o)}>
              {selection().label + " ⌄"}
          </Button>
        }>
        <For each={options()} keyed={optionValue}>
          {option => {
            const current = liveChoice(option);
            return <Button id={props.id ? `${props.id}-option-${optionValue(option())}` : undefined}
              role="option" theme={props.theme}
              name={choices().get(optionValue(option()))?.name}
              selected={value() === optionValue(option())} disabled={optionDisabled(option())}
              variant={value() === optionValue(option()) ? "default" : "ghost"}
              onClick={() => choose(current())}>
              {(value() === optionValue(option()) ? "✓ " : "") + optionLabel(option())}
            </Button>;
          }}
        </For>
      </DropdownMenu>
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
      <Input value={query()} disabled={selectDisabled(props)} theme={props.theme} name={props.name}
        placeholder={props.placeholder || "Filter..."} onInput={setQuery} />
      <SelectMenu {...props} id={props.id ? `${props.id}-select` : undefined} matches={filtered()} />
    </column>
  );
}

/** UI Kit primitive for the `Command` component. */
export function Command(props: CommandProps) {
  const [search, setSearch] = createSignal("");
  const fallback = createUniqueId();
  const id = () => props.id ?? `command-${fallback}`;
  const items = createMemo(() => {
    const q = search().toLowerCase();
    return (props.items ?? []).filter(it => it.label.toLowerCase().includes(q));
  });
  // Give each occurrence its own identity while Solid tracks reordered objects.
  const rows = mapArray(items, item => ({ item }));
  // A refreshed list can reuse the same rows with new labels or disabled states.
  const labelAt = (index: number) => items()[index]?.label ?? "";
  const disabled = (index: number) => !!items()[index]?.disabled;
  const enabled = createMemo(() => rows().filter((_, index) => !disabled(index)));
  // The first enabled occurrence is active even before keyboard or pointer input.
  const [active, setActive] = createSignal<CommandRow | undefined>(previous => {
    const list = enabled();
    return previous && list.includes(previous) ? previous : list[0];
  });
  function resetSearch(value: string) {
    // An unchanged query does not recompute the list, so pin its first row now.
    setActive(value === search() ? enabled()[0] : undefined);
    setSearch(value);
  }
  const emptyLabel = "No commands found";
  const labels = createMemo(() => repeatedLabels(items(), item => item.label));
  function description(index: number, includePosition: boolean) {
    const label = labelAt(index);
    const { seen, duplicates } = labels();
    if (!includePosition && label.trim() && !duplicates.has(label.trim())) return label;
    return positionedName(label, index, rows().length, seen);
  }
  const activeDescription = createMemo(() => {
    const row = active();
    if (!row) return rows().length ? "No enabled commands" : emptyLabel;
    return description(rows().indexOf(row), true);
  });
  const currentRows = liveChoice(enabled);
  function choose(row: CommandRow) {
    if (!currentRows()?.includes(row)) return;
    setActive(row);
    row.item.onSelect?.();
  }
  function command(event: { key?: string }) {
    const list = currentRows(event);
    if (!list) return;
    const row = active();
    if (event.key === "escape") {
      resetSearch("");
      props.onCancel?.();
    } else if (row && event.key === "enter") {
      if (!row.item.disabled) row.item.onSelect?.();
    } else if (row && (event.key === "up" || event.key === "down")) {
      const step = event.key === "up" ? -1 : 1;
      setActive(list[(list.indexOf(row) + step + list.length) % list.length]);
    }
  }
  return (
    <column id={id()} gap={6} borderColor={themes.dark.border} borderWidth={1} radius={8} padding={8}>
      <input id={`${id()}-input`} role="textbox" name={props.placeholder?.trim() ? props.placeholder : "Search commands"}
        description={activeDescription()}
        data-command-input={true} autoFocus={props.autoFocus}
        value={search()} placeholder={props.placeholder || "Type a command..."}
        onCommand={command}
        onInput={(ev: { value?: string; text?: string }) => {
          const value = ev.value ?? ev.text;
          if (typeof value !== "string" || !currentRows(ev)) return;
          resetSearch(value);
        }} />
      <scroll id={`${id()}-list`} role="listbox" name="Commands" maxHeight={180}>
        <For each={rows()}>
          {(row, index) => {
            const label = () => labelAt(index());
            return (
              <Button role="option" tabIndex={-1} name={description(index(), false)}
                disabled={disabled(index())} selected={active() === row}
                variant={active() === row ? "secondary" : "ghost"} onClick={() => choose(row)}>{label()}</Button>
            );
          }}
        </For>
        <Show when={items().length === 0}><label>{emptyLabel}</label></Show>
      </scroll>
    </column>
  );
}

/** UI Kit primitive for the `Menubar` component. */
export function Menubar(props: MenubarProps) {
  const menus = () => props.menus || [];
  return (
    <row id={props.id} role="menubar" name={controlName(props.name)} gap={6}>
      <For each={menus()}>
        {(m: MenuItem) => {
          const label = createMemo(() => m.label);
          const name = () => contentName(label());
          return (
            <button variant="ghost" size="sm" role={m.onSelect && name() ? "menuitem" : undefined}
              name={name()} onClick={m.onSelect}>
              {label()}
            </button>
          );
        }}
      </For>
    </row>
  );
}

/** UI Kit primitive for the `NavigationMenu` component. */
export function NavigationMenu(props: NavigationMenuProps) {
  const items = () => props.items || [];
  return (
    <row id={props.id} role="navigation" name={controlName(props.name)} gap={8}>
      <For each={items()}>
        {(it: NavigationItem) => <button variant="ghost" size="sm" onClick={() => props.onNavigate?.(it.href)}>{it.label}</button>}
      </For>
    </row>
  );
}
