// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import { Dialog, Input } from "../../packages/ui-kit/solid/index.js";
import { Action, applications, searchKey, theme } from "./app.tsx";
import { registerMessages, t } from "./i18n.ts";
import { canOpenApplication, sections, type PaneProps } from "./workspace-ui.tsx";

// Keep the command set local and closed. A search term may narrow this list,
// but it can never become an action, an app ID or a privileged approval.
const destinations = [
  ...sections.map(item => ({ id: item.id, get label() { return item.label; }, page: true })),
  ...applications.map(item => ({ id: item.id, get label() { return t(item.label); }, page: false })),
];

export function WorkspaceFind(props: PaneProps & { onInstalledSearch: (term: string) => void }) {
  const [open, setOpen] = createSignal(false);
  const [query, setQuery] = createSignal("");
  const results = createMemo(() => {
    const text = searchKey(query().trim());
    return destinations.filter(({ id, label, page }) =>
      (searchKey(label).includes(text) || searchKey(id).includes(text))
      && (page || canOpenApplication(props.state, id)));
  });
  const change = (value: boolean) => {
    setOpen(value);
    if (!value) setQuery("");
  };
  // A window command may only reveal the same empty search as the button.
  // No key data, app identity or permission request crosses into this VM.
  let lastFind = 0;
  createEffect(() => props.state.workspace, command => {
    if (command?.findRequest === true && command.revision > lastFind) {
      lastFind = command.revision;
      change(true);
    }
  });
  const visit = (item: (typeof destinations)[number]) => {
    if (!open() || !results().includes(item)) return;
    change(false);
    if (item.page) props.request("workspace", { section: item.id });
    else props.request(item.id);
  };
  const managerAvailable = () => props.state.workspace?.managerAvailable === true;
  const searchInstalled = () => {
    if (!open() || !managerAvailable()) return;
    const term = query().trim();
    if (term.length === 0) return;
    change(false);
    props.onInstalledSearch(term);
  };
  return (
    <Dialog id="workspace-search" theme={theme().name} open={open()} onOpenChange={change}
      dismissOnEscape dismissOnOutside name={t("Find a page or app")}
      trigger={<Action id="workspace-find" compact quiet onClick={() => change(true)}>Find</Action>}>
      <column gap={12} width={248} minWidth={0}>
        <row align="center" justify="between">
          <label fontWeight="bold" fontSize={17} color={theme().ink}>{t("Go to")}</label>
          <Action id="find-close" compact quiet onClick={() => change(false)}>Close</Action>
        </row>
        <Input id="find-input" autoFocus theme={theme().name} name={t("Find a page or app")}
          placeholder={managerAvailable() ? t("Page or app") : t("Page or built-in app")} value={query()} onInput={setQuery} />
        <row flexWrap={true} gap={6} minWidth={0}>
          <For each={results()} fallback={
            <label id="find-empty" role="status" color={theme().muted}>{t("No matching pages or built-in apps.")}</label>
          }>
            {item => (
              <column width={120} minWidth={0}>
                <Action id={"find-" + item.id} fullWidth onClick={() => visit(item)}>{item.label}</Action>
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

registerMessages("zh-CN", {
  "Find a page or app": "查找页面或应用",
  "Find": "查找",
  "Go to": "前往",
  "Close": "关闭",
  "Page or app": "页面或应用",
  "Page or built-in app": "页面或内置应用",
  "No matching pages or built-in apps.": "没有匹配的页面或内置应用。",
  "Search installed apps": "搜索已安装应用",
});
