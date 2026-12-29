// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createEffect, createMemo, createSignal, flush, For, Show, untrack } from "solid-js";
import { Button, Dialog } from "../../packages/ui-kit/solid/index.js";
import { resolveTheme } from "../../packages/ui-kit/tokens.js";
import { Action, applications, searchKey, theme } from "./app.tsx";
import { canOpenApplication, sections, type PaneProps } from "./workspace-ui.tsx";

// Keep the command set local and closed. A search term may narrow this list,
// but it can never become an action, an app ID or a privileged approval.
const destinations = [
  ...sections.map(item => ({ ...item, page: true })),
  ...applications.map(item => ({ ...item, page: false })),
];

const chineseNames = new Map<string, string>([
  ["home", "首页"],
  ["apps", "应用"],
  ["activity", "活动"],
  ["control", "控制"],
  ["settings", "设置"],
  ["reader", "阅读器"],
  ["board", "暂存板"],
  ["files", "文件管理器"],
  ["images", "图片"],
  ["books", "图书"],
  ["video", "视频"],
]);

const fullNames = new Map<string, string>([
  ["reader", "Feed Reader"],
  ["board", "Staging Board"],
  ["files", "File Manager"],
]);

export function WorkspaceFind(props: PaneProps & { onInstalledSearch: (term: string) => void }) {
  const [open, setOpen] = createSignal(false);
  const [query, setQuery] = createSignal("");
  const [current, setCurrent] = createSignal<(typeof destinations)[number]>();
  const inputTheme = () => resolveTheme(theme().name);
  const matches = (value: string) => {
    const text = searchKey(value.trim());
    // Preserve short-label navigation even when a matching app becomes unavailable.
    const direct = destinations.filter(({ id, label }) => {
      const name = chineseNames.get(id);
      return searchKey(label).includes(text) || (name && searchKey(name).includes(text));
    });
    const candidates = direct.length ? direct : destinations.filter(({ id }) => {
      const name = fullNames.get(id);
      return name && searchKey(name).includes(text);
    });
    return candidates.filter(({ id, page }) => page || canOpenApplication(props.state, id));
  };
  const results = createMemo(() => matches(query()));
  // Keep the user's choice through a refresh. If it is no longer available,
  // Enter must not open the result that took its place.
  const active = createMemo(() => results().find(item => item === current()));
  const change = (value: boolean) => {
    // Only opening or editing the query can pick a default. If the initial
    // list was empty, a later host update cannot choose on the user's behalf.
    if (value && !open()) setCurrent(matches(query())[0]);
    setOpen(value);
    if (!value) {
      setQuery("");
      setCurrent(undefined);
    }
  };
  // The window shortcut can only reveal the same search as the button.
  // It cannot choose a destination or grant access.
  let lastFind = 0;
  createEffect(() => props.state.workspace, command => {
    if (command?.findRequest === true && command.revision > lastFind) {
      lastFind = command.revision;
      untrack(() => change(true));
    }
  });
  // Edits, navigation and dismissal may arrive before the next tick. Resolve
  // each command against the preceding input without replacing the editor.
  const visit = (item: (typeof destinations)[number]) => {
    if (!open() || !results().includes(item)) return;
    change(false);
    if (item.page) props.request("workspace", { section: item.id });
    else props.request(item.id);
  };
  function command(event: { key?: string }) {
    flush();
    if (!open()) return;
    if (event.key === "escape") {
      change(false);
      return;
    }
    const item = active();
    if (event.key === "enter") {
      if (item) visit(item);
    } else if (event.key === "up" || event.key === "down") {
      const items = results();
      if (!items.length) return;
      const step = event.key === "up" ? -1 : 1;
      const index = item ? items.indexOf(item) : step > 0 ? -1 : 0;
      setCurrent(items[(index + step + items.length) % items.length]);
    }
  }
  const managerAvailable = () => props.state.workspace?.managerAvailable === true;
  const searchInstalled = () => {
    flush();
    if (!open() || !managerAvailable()) return;
    const term = query().trim();
    if (term.length === 0) return;
    change(false);
    props.onInstalledSearch(term);
  };
  return (
    <Dialog id="workspace-search" theme={theme().name} open={open()} onOpenChange={change}
      dismissOnEscape dismissOnOutside name="Find a page or app"
      trigger={<Action id="workspace-find" compact quiet onClick={() => change(true)}>Find</Action>}>
      <column gap={12} width={248} minWidth={0}>
        <row align="center" justify="between">
          <label fontWeight="bold" fontSize={17} color={theme().ink}>Go to</label>
          <Action id="find-close" compact quiet onClick={() => change(false)}>Close</Action>
        </row>
        <input id="find-input" role="textbox" autoFocus data-command-input={true}
          theme={theme().name} color={inputTheme().foreground} background={inputTheme().input}
          name="Find a page or app" value={query()}
          placeholder={managerAvailable() ? "Page or app" : "Page or built-in app"}
          onCommand={command} onInput={(event: { value?: string; text?: string }) => {
            flush();
            if (!open()) return;
            const value = event.value ?? event.text ?? "";
            if (value === query()) return;
            // Committing the same search in a different width or case must
            // preserve the result chosen with the arrow keys.
            const changed = searchKey(value.trim()) !== searchKey(query().trim());
            setQuery(value);
            if (changed) setCurrent(matches(value)[0]);
          }} />
        <Show when={!active() && results().length}>
          <label id="find-unavailable" role="status" width="full" color={theme().muted}>
            {current() ? "This app is unavailable. Choose another result." : "Results changed. Choose a result."}
          </label>
        </Show>
        <row id="find-results" role={results().length ? "listbox" : undefined}
          name="Matching pages and apps" flexWrap={true} gap={6} minWidth={0}>
          <For each={results()} fallback={
            <label id="find-empty" role="status" color={theme().muted}>No matching pages or built-in apps.</label>
          }>
            {item => (
              <column width={120} minWidth={0}>
                <Button id={"find-" + item.id} role="option" theme={theme().name} name={item.label}
                  selected={active() === item} variant={active() === item ? "default" : "secondary"}
                  onFocus={() => {
                    flush();
                    if (open() && results().includes(item)) setCurrent(item);
                  }}
                  onClick={() => { flush(); visit(item); }}>{item.label}</Button>
              </column>
            )}
          </For>
        </row>
        <Show when={managerAvailable() && query().trim()}>
          <Action id="find-installed" fullWidth onClick={searchInstalled}>Search installed apps</Action>
        </Show>
      </column>
    </Dialog>
  );
}
