// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createMemo, createSignal, For, Show } from "solid-js";
import { WorkspaceAction as Action, applications, Heading, theme, type Theme } from "./app.tsx";
import { DataTable, Resizable } from "../../packages/ui-kit/solid/index.js";
import {
  Box, canOpenApplication, providerVersion, runningSummary, runtimeLabel, sameRelease,
  type InstalledAccessState, type InstalledRelease, type PaneProps, type ShellState,
} from "./workspace-ui.tsx";

const layouts = [["columns", "Tabs"], ["rows", "Sidebar"], ["deck", "Split deck"]] as const;
const sections = [
  { id: "privacy", title: "Privacy & security" },
  { id: "runtime", title: "Runtime & resources" },
  { id: "services", title: "Services & connections" },
  { id: "about", title: "About & recovery" },
] as const;

function appStatus(state: ShellState, id: string) {
  // A VM can still be running when the provider could not load its library.
  if (state.unavailable?.includes(id)) return "Not installed";
  if (state.disabled?.includes(id)) return "Disabled";
  if (state.failed?.includes(id)) return "Could not load";
  const app = state.workspace?.apps.find(item => item.name === id);
  if (!app) return "Status unavailable";
  if (!app.running) return "Stopped";
  return app.visible ? "In layout" : "Running";
}

function RuntimeApps(props: PaneProps) {
  const [ascending, setAscending] = createSignal(true);
  const [page, setPage] = createSignal(0);
  const [pageSize, setPageSize] = createSignal(6);
  const rows = createMemo(() => applications.map(item => ({
    id:item.id, name:item.label + " · " + appStatus(props.state,item.id),
  })).sort((left,right) => (left.name < right.name ? -1 : left.name > right.name ? 1 : 0) * (ascending() ? 1 : -1)));
  const lastPage = () => Math.max(0, Math.ceil(rows().length / pageSize()) - 1);
  const currentPage = () => Math.min(page(),lastPage());
  const visible = createMemo(() => rows().slice(currentPage()*pageSize(),(currentPage()+1)*pageSize()));
  return (
    <column gap={8} minWidth={0}>
      <Heading level={3}>Built-in apps</Heading>
      <DataTable id="settings-runtime-table" name="Built-in apps" theme={theme().name} rows={visible()}
        rowHeight={40} height={visible().length*40}
        onSort={() => {setAscending(value => !value);setPage(0);}}
        columns={[
          {key:"name",header:"Application · state",render:row =>
            <label id={"settings-status-"+String(row().id)} fontSize={14}>{String(row().name)}</label>},
          {key:"open",header:"Open",sortable:false,render:row =>
            <Action id={"settings-run-"+String(row().id)} compact
              disabled={!canOpenApplication(props.state,String(row().id))}
              onClick={() => props.request(String(row().id))}>
              {"Open "+(applications.find(app=>app.id===row().id)?.label ?? "app")}
            </Action>},
        ]}/>
      <row gap={8} flexWrap={true}>
        <Action id="settings-runtime-page-size" compact onClick={() => {setPageSize(value=>value===6?3:6);setPage(0);}}>
          {pageSize()===6 ? "Show 3 per page" : "Show all 6"}
        </Action>
        <Action id="settings-runtime-previous" compact disabled={currentPage()===0} onClick={()=>setPage(currentPage()-1)}>Previous apps</Action>
        <label id="settings-runtime-page">{"Page "+(currentPage()+1)+" of "+(lastPage()+1)}</label>
        <Action id="settings-runtime-next" compact disabled={currentPage()>=lastPage()} onClick={()=>setPage(currentPage()+1)}>Next apps</Action>
      </row>
      <row><Action id="settings-runtime-apps" compact onClick={() =>
        props.request("workspace", { section: "apps" })}>Review apps</Action></row>
    </column>
  );
}

function RuntimeDetails(props: PaneProps) {
  return <column minWidth={0} gap={8}>
    <label color={theme().ink} width="full">{runtimeLabel(props.state.workspace)}</label>
    <row align="center" flexWrap={true} gap={8}>
      <label id="settings-runtime-revision" color={theme().muted}>
        {"Scene revision " + props.state.workspace?.revision}
      </label>
      <Action id="settings-runtime-refresh" compact onClick={() =>
        props.request("workspace", { section: "settings" })}>Refresh</Action>
    </row>
    <Show when={props.state.workspace?.apps.length}>
      <row align="center" flexWrap={true} gap={8}>
        <label color={theme().muted}>Session total</label>
        <label color={theme().ink}>{runningSummary(props.state.workspace?.apps ?? [])}</label>
      </row>
    </Show>
    <row gap={8} flexWrap={true}>
      <Action id="settings-runtime-control" onClick={() => props.request("workspace", {section:"control"})}>Inspect runtime</Action>
      <Show when={canOpenApplication(props.state, "files")}>
        <Action id="settings-runtime-files" onClick={() => props.request("files")}>Check storage</Action>
      </Show>
    </row>
  </column>;
}

function RuntimePane(props: PaneProps) {
  const [split, setSplit] = createSignal(false);
  const [percent, setPercent] = createSignal(35);
  // These mounted component owners belong to this pane, not either layout.
  // Switching layout keeps app sorting/paging state and retires drag controls.
  const details = <RuntimeDetails state={props.state} request={props.request}/>;
  const apps = <RuntimeApps state={props.state} request={props.request}/>;
  return <column width="full" minWidth={0} gap={8}>
    <row><Action id="settings-runtime-split-toggle" compact onClick={()=>setSplit(value=>!value)}>
      {split() ? "Stack runtime panels" : "Resize runtime panels"}
    </Action></row>
    <Show when={split()} fallback={<column width="full" minWidth={0} gap={8}>{details}{apps}</column>}>
      <Resizable id="settings-runtime-panels" theme={theme().name} percent={percent()} onPercentChange={setPercent}
        minPercent={20} maxPercent={80} name="Runtime panel width" left={details} right={apps}/>
    </Show>
  </column>;
}

export type ReviewCapability = "storage.app" | "file.picker";
type SettingsProps = PaneProps & { review: (capability: ReviewCapability) => void };

function policyLabel(state: InstalledAccessState, storage: boolean) {
  switch (state) {
    case "checking": return "Checking access…";
    case "granted": return storage ? "Storage allowed" : "Feed requests allowed";
    case "denied": return "Access blocked";
    case "revoked": return "Access revoked";
    case "unsupported": return "Unsupported on this platform";
    case "not_requested": return storage ? "Not requested yet" : "Choose a feed each time";
    case "prompt_required": return "Approval required";
    default: return "Could not verify access. Close the app and try again.";
  }
}

// Only the trusted host can change access. Preserve the host's original
// catalog index when filtering, so the gesture identifies the exact live row.
export function AccessReview(props: PaneProps & { capability: ReviewCapability; close: () => void }) {
  const session = () => props.state.workspace;
  const appAt = (index: number) => session()?.installed[index];
  const matches = createMemo(() => session()?.installed.flatMap((app, index) =>
    app.publisher && app.digest && app.capabilities?.includes(props.capability) ? [index] : []) ?? []);
  const accessAt = (index: number) => {
    const access = appAt(index)?.access;
    return access?.capability === props.capability ? access.state : undefined;
  };
  const storage = () => props.capability === "storage.app";
  const incomplete = () => session()?.catalogIncomplete
    || session()?.installed.some(app => !app.publisher || !app.digest || !app.capabilities);
  const checking = createMemo(() => matches().some(index => accessAt(index) === "checking"));
  // Remember only the release the user checked. Access always comes from the live row.
  const [checked, setChecked] = createSignal<InstalledRelease>();
  function check(index: number, release: InstalledRelease) {
    const app = appAt(index);
    if (!app?.enabled || app.running || !app.publisher || !app.digest || !app.capabilities?.includes(props.capability) ||
        session()?.managerOpen || checking() || !sameRelease(release, app)) return;
    const { id, version, publisher, digest } = app;
    setChecked({ id, version, publisher, digest });
    props.request("review_installed_access", { id, capability: props.capability });
  }
  const changed = () => {
    const previous = checked();
    if (!previous || session()?.managerOpen || incomplete()) return false;
    return !matches().some(index => sameRelease(previous, appAt(index)));
  };
  return (
    <Box title={storage() ? "Private storage" : "Feed requests"}>
      <column id="access-declarations" minWidth={0} gap={10}>
        <label width="full" color={theme().ink}>
          {storage() ? "Blocking storage keeps the app’s private data."
            : "Allowing requests still requires you to choose a feed each time."}
        </label>
        <label id="access-manager-state" role="status" width="full" color={theme().muted}>
          {session()?.platform === "web"
            ? storage()
              ? "Match the app ID and version. Choose Check access or Refresh access on that row to block or restore private storage."
              : matches().some(index => appAt(index)?.canPickFeed)
                ? "Check the app ID and version. Choose Check access or Refresh access to allow or block feed requests."
                : "Feed requests for installed apps are unavailable on the web."
            : (session()?.managerOpen ? "In the open manager, " : "Choose Manage packages, then ")
              + "match the app ID and version. Choose Manage → "
              + (storage() ? "Storage access" : "Feed requests")
              + " to check current access, block it or restore it."}
        </label>
        <Heading level={3}>Apps that requested access</Heading>
        <Show when={incomplete()}>
          <label id="access-incomplete" role="alert" color={theme().warn}>Some packages could not be verified.</label>
        </Show>
        <Show when={!session()?.catalogLoading} fallback={<label color={theme().muted}>Checking installed apps…</label>}>
          <Show when={changed()}>
            <label id="access-changed" role="alert" width="full" color={theme().warn}>
              The app changed or was removed. Check access again if it’s listed.
            </label>
          </Show>
          <Show when={!matches().length && !incomplete()}>
            <label id="access-empty" color={theme().muted}>No installed apps requested this access.</label>
          </Show>
          <For each={matches()}>
            {index => {
              // A status tick must not replace a focused control. A different
              // signed release in the same slot must retire the old listener.
              const current = () => appAt(index);
              const release = createMemo(current, { equals: sameRelease });
              return (
                <Show when={release()} keyed>
                  {app => (
                    <column gap={4} minWidth={0} padding={10} radius={10} background={theme().group}>
                      <Heading level={3}>{current()?.label}</Heading>
                      <label width="full" color={theme().ink}>{app.id + " · v" + app.version}</label>
                      <label width="full" color={theme().muted}>{"Declared · " + props.capability}</label>
                      <Show when={current()?.running || !current()?.enabled || session()?.managerOpen} fallback={
                        <column gap={4}>
                          <Show when={accessAt(index)}>
                            {value => <label width="full" role="status" color={theme().ink}>
                              {policyLabel(value(), storage())}
                            </label>}
                          </Show>
                          <row>
                            <Action id={"access-" + (storage() ? "storage-" : "feed-") + index} compact
                              disabled={checking()} onClick={() => check(index, app)}>
                              {accessAt(index) ? "Refresh access" : "Check access"}
                            </Action>
                          </row>
                        </column>
                      }>
                        <label width="full" role="status" color={theme().warn}>
                          {current()?.running ? "Close the app before reviewing access."
                            : !current()?.enabled ? "App disabled." : "Check again when the manager closes."}
                        </label>
                      </Show>
                    </column>
                  )}
                </Show>
              );
            }}
          </For>
        </Show>
        <row>
          <Action id="access-all" compact onClick={props.close}>Show all apps</Action>
        </row>
      </column>
    </Box>
  );
}

function MoreSettings(props: SettingsProps) {
  const [section, setSection] = createSignal<(typeof sections)[number]>();
  const session = () => props.state.workspace;
  const shell = () => session()?.apps.find(app => app.name === "shell" || app.name === "shell-deck");
  const go = (section: "apps" | "control" | "activity") => props.request("workspace", { section });
  return (
    <Box title={section()?.title || "This workspace"}>
      <Show when={section()} fallback={
        <For each={sections}>
          {entry => (
            <Action id={"settings-open-" + entry.id} fullWidth onClick={() => setSection(entry)}>
              {entry.title}
            </Action>
          )}
        </For>
      }>
        {entry => (
          <column id={"settings-view-" + entry().id} gap={12} minWidth={0}>
            <row>
              <Action id="settings-back" compact onClick={() => setSection(undefined)}>Back to settings</Action>
            </row>
            <Show when={entry().id === "privacy"}>
              <label color={theme().muted} width="full">
                An app can declare a capability without receiving permission. Review its details in Apps.
              </label>
              <Show when={session()?.managerAvailable}>
                <Heading level={3}>Installed app requests</Heading>
                <row gap={8} flexWrap={true}>
                  <Action id="settings-private-storage" onClick={() => props.review("storage.app")}>Private storage</Action>
                  <Action id="settings-feed-requests" onClick={() => props.review("file.picker")}>Feed requests</Action>
                </row>
              </Show>
              <label color={theme().muted} width="full">
                On desktop, use App connections to review sharing between Reader, Board and Files.
              </label>
              <row>
                <Action id="settings-privacy-apps" onClick={() => go("apps")}>Review apps</Action>
              </row>
            </Show>
            <Show when={entry().id === "runtime"}>
              <RuntimePane state={props.state} request={props.request}/>
            </Show>
            <Show when={entry().id === "services"}>
              <label id="settings-control-status" width="full" color={theme().ink}>
                {session()?.controlAvailable ? "Developer control is available." : "Developer control is unavailable."}
              </label>
              <label id="settings-manager-status" width="full" color={theme().ink}>
                {!session()?.managerAvailable ? "Package manager unavailable."
                  : session()?.managerOpen ? "Package manager open." : "Package manager available."}
              </label>
              <row flexWrap={true} gap={8}>
                <Action id="settings-services-control" onClick={() => go("control")}>View session</Action>
                <Show when={session()?.managerAvailable}>
                  <Action id="settings-services-apps" onClick={() => go("apps")}>View apps</Action>
                </Show>
              </row>
            </Show>
            <Show when={entry().id === "about"}>
              <label id="settings-platform" width="full" color={theme().ink}>{"Cavetto · " + runtimeLabel(session())}</label>
              <Show when={shell()}>
                {app => <label color={theme().muted}>{"Shell · " + providerVersion(app())}</label>}
              </Show>
              <label color={theme().muted} width="full">
                After an interruption, review the latest save before trying again. Check Apps for unavailable releases.
              </label>
              <row gap={8} flexWrap={true}>
                <Action id="settings-recovery-activity" onClick={() => go("activity")}>Review saves</Action>
                <Action id="settings-recovery-apps" onClick={() => go("apps")}>Check apps</Action>
              </row>
            </Show>
          </column>
        )}
      </Show>
    </Box>
  );
}

export function Settings(props: SettingsProps) {
  const active = () => props.state.workspace?.theme || "dark";
  function chooseTheme(next: Theme) {
    // A failed read can leave the fallback theme active. Allow an explicit retry.
    if (next === active() && !props.state.workspace?.prefsError) return;
    props.request("appearance", { theme: next });
  }
  return (
    <row width="full" minWidth={0} flexWrap={true} gap={14} align="start" flexShrink={0}>
      <column width={340} minWidth={224} flexGrow={1} flexShrink={1} gap={14}>
        <Box title="Appearance">
          <label id="appearance-summary" color={theme().muted}>
            {active() === "light" ? "Light theme" : "Dark theme"}
          </label>
          <row gap={6} flexWrap={true}>
            <Action id="theme-dark" primary={active() === "dark"}
              onClick={() => chooseTheme("dark")}>Dark</Action>
            <Action id="theme-light" primary={active() === "light"}
              onClick={() => chooseTheme("light")}>Light</Action>
          </row>
          <Show when={props.state.workspace?.prefsError}>
            <label id="appearance-error" role="alert" width="full" color={theme().bad}>
              Could not load or save theme preferences. Check your profile and try again.
            </label>
          </Show>
        </Box>
        <Box title="General">
          <label color={theme().muted}>App layout</label>
          <row gap={6} flexWrap={true}>
            <For each={layouts}>
              {choice => (
                <Action id={"settings-" + choice[0]} primary={props.state.skin === choice[0]}
                  onClick={() => props.request("switch_skin", { skin: choice[0] })}>{choice[1]}</Action>
              )}
            </For>
            <Show when={props.state.workspace?.platform === "web"}>
              <Action id="settings-layout-reset" quiet
                onClick={() => props.request("reset_shell_layout")}>Reset layout</Action>
            </Show>
          </row>
        </Box>
      </column>
      <column width={366} minWidth={224} flexGrow={1} flexShrink={1} gap={14}>
        <Box title="Storage & data">
          <label width="full" fontSize={13} color={theme().muted}>Browse Cavetto Home and check file and app storage.</label>
          <row flexWrap={true} gap={8}>
            <Action id="settings-files" disabled={!canOpenApplication(props.state, "files")}
              onClick={() => props.request("files")}>Open Files</Action>
            <Action id="settings-history" onClick={() => props.request("workspace", { section: "activity" })}>
              Save history
            </Action>
          </row>
        </Box>
        <MoreSettings state={props.state} request={props.request} review={props.review} />
      </column>
    </row>
  );
}
