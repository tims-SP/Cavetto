import { createMemo, createSignal, For, Show } from "solid-js";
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
      <For each={items()}>
        {(it) => (
          <Collapsible
            title={it.title}
            open={openKey() === it.value}
            onOpenChange={(next) => setOpenKey(next ? it.value : null)}
          >
            {it.content}
          </Collapsible>
        )}
      </For>
    </column>
  );
}

export function Tabs(props) {
  const items = () => props.items || [];
  const active = () => props.value ?? items()[0]?.value;
  return (
    <column id={props.id} gap={6}>
      <row role="tablist" gap={4}>
        <For each={items()}>
          {(it) => (
            <button
              role="tab"
              selected={active() === it.value}
              background={active() === it.value ? themes.dark.primary : themes.dark.secondary}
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
            <For each={options()}>
              {(opt) => (
                <button variant="ghost" onClick={() => { props.onValueChange?.(opt.value); setOpen(false); }}>
                  {opt.label}
                </button>
              )}
            </For>
          </column>
        </overlay_scope>
      </Show>
    </column>
  );
}

export function Combobox(props) {
  const [query, setQuery] = createSignal("");
  const filtered = createMemo(() => {
    const q = query().toLowerCase();
    return (props.options || []).filter((o) => o.label.toLowerCase().includes(q));
  });
  return (
    <column id={props.id} gap={4}>
      <input value={query()} placeholder={props.placeholder || "Filter..."} onInput={(ev) => setQuery(ev.value ?? ev.text ?? "")} />
      <Select {...props} id={props.id ? `${props.id}-select` : undefined} options={filtered()} />
    </column>
  );
}

export function Command(props) {
  const [search, setSearch] = createSignal("");
  const items = createMemo(() => {
    const q = search().toLowerCase();
    return (props.items || []).filter((it) => it.label.toLowerCase().includes(q));
  });
  return (
    <column id={props.id} role="listbox" gap={6} borderColor={themes.dark.border} borderWidth={1} radius={8} padding={8}>
      <input value={search()} placeholder={props.placeholder || "Type a command..."} onInput={(ev) => setSearch(ev.value ?? ev.text ?? "")} />
      <scroll maxHeight={180}>
        <For each={items()}>
          {(it) => (
            <button variant="ghost" onClick={() => it.onSelect?.()}>{it.label}</button>
          )}
        </For>
      </scroll>
    </column>
  );
}

export function Menubar(props) {
  const menus = () => props.menus || [];
  return (
    <row id={props.id} role="menubar" gap={6}>
      <For each={menus()}>
        {(m) => <button variant="ghost" size="sm" onClick={m.onSelect}>{m.label}</button>}
      </For>
    </row>
  );
}

export function NavigationMenu(props) {
  const items = () => props.items || [];
  return (
    <row id={props.id} role="navigation" gap={8}>
      <For each={items()}>
        {(it) => <button variant="ghost" size="sm" onClick={() => props.onNavigate?.(it.href)}>{it.label}</button>}
      </For>
    </row>
  );
}
