import { createSignal, Show } from "solid-js";
import { themes } from "../tokens.js";

export function Collapsible(props) {
  const [internalOpen, setInternalOpen] = createSignal(false);
  const isOpen = () => props.open ?? internalOpen();
  const toggle = () => {
    const next = !isOpen();
    setInternalOpen(next);
    props.onOpenChange?.(next);
  };
  return (
    <column id={props.id} gap={4}>
      <button variant="ghost" onClick={toggle}>{props.title || "Toggle"}</button>
      <Show when={isOpen()}>{props.children}</Show>
    </column>
  );
}

export function Accordion(props) {
  const items = () => props.items || [];
  const [openKey, setOpenKey] = createSignal(props.defaultValue || null);
  return (
    <column id={props.id} gap={4}>
      {items().map((it) => (
        <Collapsible
          title={it.title}
          open={openKey() === it.value}
          onOpenChange={(next) => setOpenKey(next ? it.value : null)}
        >
          {it.content}
        </Collapsible>
      ))}
    </column>
  );
}

export function Tabs(props) {
  const items = () => props.items || [];
  const active = () => props.value ?? items()[0]?.value;
  return (
    <column id={props.id} gap={6}>
      <row role="tablist" gap={4}>
        {items().map((it) => (
          <button
            role="tab"
            selected={active() === it.value}
            background={active() === it.value ? themes.dark.primary : themes.dark.secondary}
            onClick={() => props.onValueChange?.(it.value)}
          >
            {it.label}
          </button>
        ))}
      </row>
      {items().find((it) => it.value === active())?.content}
    </column>
  );
}

export function Select(props) {
  const [open, setOpen] = createSignal(false);
  const options = () => props.options || [];
  const currentLabel = () => options().find((o) => o.value === props.value)?.label || props.placeholder || "Select...";
  return (
    <column id={props.id} gap={2}>
      <button id={props.id ? `${props.id}-trigger` : undefined} onClick={() => setOpen((o) => !o)}>
        {currentLabel()}
      </button>
      <Show when={open()}>
        <overlay_scope overlayScope="menu" anchorRef={props.id ? `${props.id}-trigger` : undefined} open={true} onDismiss={() => setOpen(false)}>
          <column gap={2}>
            {options().map((opt) => (
              <button variant="ghost" onClick={() => { props.onValueChange?.(opt.value); setOpen(false); }}>
                {opt.label}
              </button>
            ))}
          </column>
        </overlay_scope>
      </Show>
    </column>
  );
}

export function Combobox(props) {
  const [query, setQuery] = createSignal("");
  const filtered = () => (props.options || []).filter((o) => o.label.toLowerCase().includes(query().toLowerCase()));
  return (
    <column id={props.id} gap={4}>
      <input value={query()} placeholder={props.placeholder || "Filter..."} onInput={(ev) => setQuery(ev.value ?? ev.text ?? "")} />
      <Select {...props} id={props.id ? `${props.id}-select` : undefined} options={filtered()} />
    </column>
  );
}

export function Command(props) {
  const [search, setSearch] = createSignal("");
  const items = () => (props.items || []).filter((it) => it.label.toLowerCase().includes(search().toLowerCase()));
  return (
    <column id={props.id} role="listbox" gap={6} borderColor={themes.dark.border} borderWidth={1} radius={8} padding={8}>
      <input value={search()} placeholder={props.placeholder || "Type a command..."} onInput={(ev) => setSearch(ev.value ?? ev.text ?? "")} />
      <scroll maxHeight={180}>
        {items().map((it) => (
          <button variant="ghost" onClick={() => it.onSelect?.()}>{it.label}</button>
        ))}
      </scroll>
    </column>
  );
}

export function Menubar(props) {
  const menus = () => props.menus || [];
  return (
    <row id={props.id} role="menubar" gap={6}>
      {menus().map((m) => <button variant="ghost" size="sm" onClick={m.onSelect}>{m.label}</button>)}
    </row>
  );
}

export function NavigationMenu(props) {
  const items = () => props.items || [];
  return (
    <row id={props.id} role="navigation" gap={8}>
      {items().map((it) => <button variant="ghost" size="sm" onClick={() => props.onNavigate?.(it.href)}>{it.label}</button>)}
    </row>
  );
}
