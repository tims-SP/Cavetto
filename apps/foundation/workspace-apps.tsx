// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createMemo, createSignal, For, Show, untrack } from "solid-js";
import { Input } from "../../packages/ui-kit/solid/index.js";
import { Action, applications, DestinationAction, Heading, searchKey, theme } from "./app.tsx";
import { Box, canOpenApplication, providerVersion, runtimeIdentity, type Connection, type PaneProps } from "./workspace-ui.tsx";

export interface AppsProps extends PaneProps {
  installedSearch: { term: string } | null;
  clearSearch: () => void;
}

type Installed = NonNullable<PaneProps["state"]["workspace"]>["installed"][number];

function sameRelease(selected: Installed, current: Installed) {
  return selected.id === current.id && selected.version === current.version
    && selected.publisher === current.publisher && selected.digest === current.digest;
}

function InstalledApps(props: PaneProps & { initialQuery?: string }) {
  const [query, setQuery] = createSignal(untrack(() => props.initialQuery ?? ""));
  // Keep the inspected release while the native manager changes the live catalog.
  // Running and enabled are properties of the installation, not the signed package.
  const [details, setDetails] = createSignal<{ app: Installed; focused: boolean }>();
  const focused = () => details()?.focused ? details()?.app : undefined;
  const installed = () => props.state.workspace?.installed ?? [];
  const android = () => props.state.workspace?.platform === "android";
  const profileNotice = () => {
    if (!android()) return;
    switch (props.state.workspace?.androidInstalledProfile) {
      case "unselected": return "No installed app profile is available in this session.";
      case "missing": return "The installed app profile has not been set up.";
      case "unavailable": return "The installed app profile could not be read.";
    }
  };
  const matching = createMemo(() => {
    const term = searchKey(query().trim());
    // Preserve catalog positions. Launch gestures are tied to these IDs by Host.
    return installed().map((_, index) => index).filter(index => {
      const app = installed()[index];
      if (focused()) return app?.id === focused()?.id;
      return app && (searchKey(app.label + " " + app.id).includes(term)
        || app.capabilities?.some(id => searchKey(id).includes(term)));
    });
  });
  return (
    <Box title="Installed apps">
      <Show when={!props.state.workspace?.managerAvailable}>
        <label id="apps-manager-unavailable" color={theme().muted}>
          {android()
            ? "Opening installed apps is unavailable in this session."
            : "Package management is unavailable in this session."}
        </label>
      </Show>
      <Show when={props.state.workspace?.catalogLoading}>
        <label id="apps-loading" role="status" color={theme().muted}>Checking installed apps…</label>
      </Show>
      <Show when={profileNotice()}>
        {message => (
          <label id="apps-profile-status" role="status" width="full" color={theme().muted}>
            {message()}
          </label>
        )}
      </Show>
      <Show when={props.state.workspace?.catalogIncomplete && !profileNotice()}>
        <label id="apps-incomplete" role="alert" width="full" color={theme().warn}>
          Some apps could not be read or verified. Check access to your profile and reopen Apps.
          Only verified entries are shown.
        </label>
      </Show>
      <Show when={!installed().length && !props.state.workspace?.catalogLoading
        && !props.state.workspace?.catalogIncomplete && !profileNotice()}>
        <label id="apps-empty" width="full" color={theme().muted}>
          {props.state.workspace?.managerAvailable || android()
            ? "No additional apps installed."
            : "Open the Cavetto desktop app to check installed packages."}
        </label>
      </Show>
      <Show when={focused()}>
        {selection => (
          <column minWidth={0} gap={6}>
            <row>
              <Action id="apps-back" compact onClick={() => setDetails(undefined)}>Back to results</Action>
            </row>
            <label id="apps-focus" width="full" color={theme().ink} fontSize={14}>
              {"Selected · " + selection().id + " · v" + selection().version}
            </label>
            <Show when={!matching().length && !props.state.workspace?.catalogLoading}>
              <label id="apps-missing" role="status" color={theme().warn}>
                This app is no longer in the verified list.
              </label>
            </Show>
            <Show when={matching().length && props.state.workspace?.managerAvailable}>
              <label id="apps-manager-help" width="full" color={theme().muted} fontSize={13}>
                {props.state.workspace?.managerOpen
                  ? "Select this ID in the package manager. Return here to check the result."
                  : "Choose Manage packages and select this ID to change the installation."}
              </label>
            </Show>
          </column>
        )}
      </Show>
      <Show when={installed().length}>
        <Show when={!focused()}>
          <Input id="apps-search" theme={theme().name} name="Find installed apps"
            placeholder="Find by name, app ID or capability"
            value={query()} onInput={value => setQuery(value)} />
        </Show>
        <Show when={!focused() && !matching().length}>
          <label id="apps-no-match" color={theme().muted}>No matching apps.</label>
        </Show>
        <For each={matching()}>
          {(index: number) => {
            const app = () => installed()[index];
            const expanded = () => {
              const current = app();
              const selected = details()?.app;
              return !!(current && selected && sameRelease(selected, current));
            };
            const changed = () => !!focused() && !expanded();
            function inspect(focus: boolean) {
              const current = app();
              if (current) setDetails({ app: current, focused: focus });
            }
            const canLaunch = () => !changed() && !props.state.workspace?.catalogLoading && !app()?.running
              && app()?.enabled && !!app()?.publisher && !!app()?.digest;
            return (
              <column minWidth={0} gap={8}>
                <row gap={8} align="center" flexWrap={true}>
                  <column flexGrow={1} flexShrink={1} width={225} minWidth={0} gap={4}>
                    <Heading level={3}>{app()?.label}</Heading>
                    <label color={theme().muted} fontSize={13}>{app()?.id + " · v" + app()?.version}</label>
                  </column>
                  <Show when={!focused() || changed()}>
                    <Action id={"apps-info-" + index} compact onClick={() =>
                      expanded() ? setDetails(undefined) : inspect(!!focused())}>
                      {changed() ? "Review changes" : expanded() ? "Close" : "Details"}
                    </Action>
                  </Show>
                  <Show when={canLaunch()} fallback={
                    <label id={"apps-status-" + index} role="status" color={app()?.running ? theme().ink : theme().warn}>
                      {app()?.running ? "Running in this workspace"
                        : props.state.workspace?.catalogLoading ? "Checking"
                        : changed() ? "Package changed"
                        : !app()?.enabled ? "Disabled" : !app()?.publisher ? "Publisher unverified" : "Package unverified"}
                    </label>
                  }>
                    <Show when={!android()}>
                      <Action id={"apps-launch-" + index} compact primary onClick={() =>
                        props.request("launch_installed", { id: app()?.id })}>Open</Action>
                    </Show>
                  </Show>
                </row>
                <Show when={expanded()}>
                  <column id={"apps-details-" + index} minWidth={0} gap={8} padding={12} radius={10}
                    background={theme().group}>
                    <Show when={!focused() && (android() || props.state.workspace?.managerAvailable)
                      && app()?.publisher && app()?.digest}>
                      <row>
                        <Action id={"apps-focus-" + index} compact onClick={() => inspect(true)}>Focus on this app</Action>
                      </row>
                    </Show>
                    <Heading level={3}>Declared capabilities</Heading>
                    <label id={"apps-capabilities-" + index} fontSize={13} color={theme().ink}>
                      {app()?.capabilities?.join(", ") || (app()?.capabilities ? "None" : "No manifest available.")}
                    </label>
                    <Show when={!android() && app()?.capabilities?.includes("storage.app")}>
                      <label id={"apps-storage-access-" + index} width="full" fontSize={13} color={theme().muted}>
                        Unless denied, this app can use its private storage on launch, including retained data.
                        This does not include Home files.
                      </label>
                    </Show>
                    <Show when={!android() && app()?.capabilities?.includes("file.picker")}>
                      <label id={"apps-picker-access-" + index} width="full" fontSize={13} color={theme().muted}>
                        {props.state.workspace?.platform === "web"
                          ? "Feed requests for installed apps are unavailable on the web."
                          : "This app can ask you to select one RSS or Atom file (up to 2 MiB) in the system dialog. "
                            + "You choose each time. The app receives the text without the file name or path."}
                      </label>
                    </Show>
                    <Show when={!android() && app()?.capabilities?.some(cap => cap !== "storage.app" && cap !== "file.picker")}>
                      <label width="full" fontSize={13} color={theme().muted}>
                        Capabilities that need your permission still require approval.
                      </label>
                    </Show>
                    <label color={theme().muted} fontSize={13}>Publisher key · SHA-256</label>
                    <label id={"apps-publisher-" + index} width="full" color={theme().ink} fontSize={13}>
                      {app()?.publisher?.match(/.{1,16}/g)?.join(" ") || "No verified publisher on record."}
                    </label>
                    <label color={theme().muted} fontSize={13}>Signed package · SHA-256</label>
                    <label id={"apps-digest-" + index} width="full" color={theme().ink} fontSize={13}>
                      {app()?.digest?.match(/.{1,16}/g)?.join(" ") || "No verified package on record."}
                    </label>
                  </column>
                </Show>
              </column>
            );
          }}
        </For>
      </Show>
    </Box>
  );
}

type BuiltIn = (typeof applications)[number];

function related(link: Connection, id: BuiltIn["id"]) {
  return id === "board" || (id === "reader" && link.capability === "collect")
    || (id === "files" && link.capability === "save" && link.provider === "file-manager") || (id === "books" && link.capability === "books_collect");
}

// A selection refers to a live Host offer. Never derive it from a catalog
// ID, a display name or the order of registered providers.
function saveChoice(link: Connection) {
  if (link.capability !== "save" || !("choice" in link)) return undefined;
  const choice = link.choice;
  return Array.isArray(choice) && choice.length === 32
    && choice.every(byte => Number.isInteger(byte) && byte >= 0 && byte <= 255) ? choice : undefined;
}

function connections(state: PaneProps["state"]) {
  const access = state.workspace?.access;
  if (!access || access.unreadable) return [];
  const saves = access.links.filter(link => link.capability === "save");
  // Core negotiates one recipient. An additional registration must neither
  // replace it nor acquire a second copy of its approval controls.
  const offers = saves.filter(link => link.version === 1 && link.caller === "staging-board"
    && link.provider && saveChoice(link));
  if (offers.length === 1 && (offers[0]?.provider !== "file-manager"
    || canOpenApplication(state, "files"))) {
    return access.links.filter(link => (link.capability === "collect" || link.capability === "books_collect") || link === offers[0]);
  }
  const [save] = saves;
  if (saves.length === 1 && save?.version === 1 && !("choice" in save)
    && save.caller === "staging-board" && save.provider === "file-manager") return access.links;
  return access.links.filter(link => (link.capability === "collect" || link.capability === "books_collect"));
}

function Connections(props: PaneProps & { app?: BuiltIn }) {
  const access = () => props.state.workspace?.access;
  const links = createMemo(() => connections(props.state));
  const retry = () => {
    const current = access();
    return current && !current.unreadable && !current.available ? current.retryRevoke : null;
  };
  const files = () => props.state.workspace?.apps.find(app => app.name === "files");
  const sharing = () => links().some(link => link.capability !== "save" && link.allowed);
  return (
    <Box title={props.app ? props.app.label + " connections" : "App connections"}>
      <Show when={retry()}>
        <label id="provider-revoke-failed" role="alert" width="full" color={theme().bad}>
          Revocation not saved. Connections are paused. Restarting may restore access.
        </label>
      </Show>
      <Show when={access()?.unreadable}>
        <label id="provider-access-error" role="alert" color={theme().bad}>
          Connections are paused. Check profile access before retrying.
        </label>
      </Show>
      <Show when={access() && !access()?.unreadable && props.app?.id !== "reader" && props.app?.id !== "books"
        && !links().some(link => link.capability === "save")}>
        <label id="provider-save-unavailable" role="status" width="full" color={theme().warn}>
          Board has no available Save v1 recipient. Check Board and Files, then review access again.
        </label>
      </Show>
      <Show when={access()?.builtin && access()?.retryAvailable}>
        <Action id="provider-access-retry" compact onClick={() => props.request("retry_builtin_access")}>Reload connections</Action>
      </Show>
      <For each={links().filter(link => !props.app || related(link, props.app.id))}>
        {(link: Connection) => {
          const collect = link.capability !== "save";
          const books = link.capability === "books_collect";
          const prefix = "provider-" + link.capability + "-";
          const choice = saveChoice(link);
          const recipient = link.provider === "file-manager" ? "Files" : link.provider;
          const mountedFiles = choice && link.provider === "file-manager";
          const ask = (change: "allow" | "confirm" | "revoke") =>
            props.request("provider_access", {
              capability: link.capability,
              change: change === "allow" && choice ? { select: choice } : change,
            });
          return (
            <column minWidth={0} gap={8}>
              <row gap={8} align="center" flexWrap={true}>
                <column width={300} minWidth={0} flexGrow={1} flexShrink={1} gap={4}>
                  <Heading level={3}>{books ? "Books to Board" : collect ? "Reader to Board" : "Board to " + recipient}</Heading>
                  <Show when={!collect && link.provider === "file-manager" && (choice || link.confirming) && files()}
                    fallback={
                      <label color={theme().muted} fontSize={13}>
                        {link.caller + " → " + link.provider + " · " + link.capability + " v" + link.version}
                      </label>
                    }>
                    {app => (
                      <label id="provider-save-recipient" width="full" color={theme().ink} fontSize={13}>
                        {["Save v1", link.provider, providerVersion(app()), runtimeIdentity(app())]
                          .filter(Boolean).join(" · ")}
                      </label>
                    )}
                  </Show>
                </column>
                <label id={prefix + "status"} color={theme().ink} fontSize={13}>
                  {link.allowed ? "Allowed" : "Not allowed"}
                </label>
                <Show when={retry() === link.capability && !link.allowed}>
                  <Action id={prefix + "revoke"} compact danger onClick={() => ask("revoke")}>Retry revocation</Action>
                </Show>
                <Show when={access()?.available && link.available !== false && !link.confirming}>
                  <Show when={link.allowed} fallback={
                    <Action id={prefix + "allow"} compact onClick={() => ask("allow")}>
                      {choice ? "Review " + recipient : "Review access"}
                    </Action>
                  }>
                    <Action id={prefix + "revoke"} compact danger onClick={() => ask("revoke")}>Revoke</Action>
                  </Show>
                </Show>
              </row>
              <Show when={mountedFiles && !link.confirming && !retry()}>
                <row gap={8} align="center" flexWrap={true}>
                  <label minWidth={180} flex={1} color={theme().muted} fontSize={13}>
                    {link.allowed && !sharing()
                      ? "Allow the source application to share with Board before saving."
                      : "Files receives only the article or source excerpt you select on Board, after you choose a destination."}
                  </label>
                  <Show when={link.allowed && sharing() && canOpenApplication(props.state, "board")}>
                    <Action id="provider-save-board" compact onClick={() => props.request("board")}>
                      Return to Board
                    </Action>
                  </Show>
                </row>
              </Show>
              <Show when={access()?.available && link.available !== false && link.confirming && !link.allowed}>
                <column id={prefix + "review"} minWidth={0} padding={12} gap={10} radius={10} background={theme().group}>
                  <label color={theme().ink}>
                    {books ? "Allow Board to read the excerpts you send from Books, including source titles, chapters, passages and text?" : collect
                      ? "Allow Board to read the articles you add from Reader, including their titles and text?"
                      : "Allow " + recipient + " to receive the selected article or source excerpt from Board after you choose a save location?"}
                  </label>
                  <label color={theme().muted} fontSize={13}>
                    {access()?.builtin ? "Access applies to these verified built-in releases. Revoking it does not delete existing files." : "Access applies to these installed versions. Revoking it does not delete existing files."}
                  </label>
                  <row gap={8} flexWrap={true}>
                    <Action id={prefix + "cancel"} onClick={() => props.request("dismiss_provider_access")}>Cancel</Action>
                    <Action id={prefix + "confirm"} primary onClick={() => ask("confirm")}>
                      {collect ? "Allow sharing" : "Allow saving"}
                    </Action>
                  </row>
                </column>
              </Show>
            </column>
          );
        }}
      </For>
      <Show when={!access()?.available && !access()?.unreadable && !retry()}>
        <label id="provider-access-readonly" color={theme().muted} fontSize={13}>
          Changing access requires a trusted desktop session.
        </label>
      </Show>
    </Box>
  );
}

function BuiltInApps(props: PaneProps & { review: (app: BuiltIn) => void }) {
  const [expanded, setExpanded] = createSignal("");
  const links = createMemo(() => connections(props.state));
  const mounted = (id: string) => props.state.workspace?.apps.find(app => app.name === id);
  return (
    <row flexWrap={true} minWidth={0} width="full" align="start" gap={14} flexShrink={0}>
      <column width={290} minWidth={230} flexGrow={1} flexShrink={1}>
        <Box title="Built in">
          <For each={applications}>
            {item => (
              <column gap={8} minWidth={0}>
                <row justify="between" align="center" gap={8} flexWrap={true}>
                  <DestinationAction name={item.id} label={item.label} state={props.state} request={props.request} />
                  <label color={theme().muted} fontSize={13}>
                    {providerVersion(mounted(item.id))}
                  </label>
                  <Show when={mounted(item.id)}>
                    <Action id={"builtin-info-" + item.id} quiet compact onClick={() =>
                      setExpanded(expanded() === item.id ? "" : item.id)}>
                      {expanded() === item.id ? "Close" : "Details"}
                    </Action>
                  </Show>
                </row>
                <Show when={expanded() === item.id && mounted(item.id)}>
                  {app => (
                    <column id={"builtin-details-" + item.id} gap={6} padding={10} radius={10} background={theme().group}>
                      <Heading level={3}>{item.label}</Heading>
                      <label color={theme().ink}>{app().running ? "Running" : "Stopped"}</label>
                      <Show when={runtimeIdentity(app())}>
                        {identity => (
                          <label id={"builtin-identity-" + item.id} color={theme().muted} fontSize={13}>
                            {identity()}
                          </label>
                        )}
                      </Show>
                      <For each={links().filter(link => related(link, item.id))}>
                        {link => (
                          <label color={theme().muted} fontSize={13}>
                            {link.capability + " · " + (link.allowed ? "Allowed" : "Not allowed")}
                          </label>
                        )}
                      </For>
                      <Show when={links().some(link => related(link, item.id))
                        && !props.state.workspace?.access?.links.some(link => link.confirming)}>
                        <row>
                          <Action id={"builtin-connections-" + item.id} compact onClick={() => props.review(item)}>
                            Review connections
                          </Action>
                        </row>
                      </Show>
                    </column>
                  )}
                </Show>
              </column>
            )}
          </For>
        </Box>
      </column>
      <column width={380} minWidth={230} flexGrow={2} flexShrink={1}>
        <InstalledApps state={props.state} request={props.request} />
      </column>
    </row>
  );
}

function AppList(props: PaneProps) {
  const [selected, setSelected] = createSignal<BuiltIn | undefined>(previous => {
    const workspace = props.state.workspace;
    return previous && workspace?.apps.some(app => app.name === previous.id)
      && connections(props.state).some(link => related(link, previous.id)) ? previous : undefined;
  });
  function back() {
    if (props.state.workspace?.access?.links.some(link => link.confirming)) {
      props.request("dismiss_provider_access");
    }
    setSelected(undefined);
  }
  // Mount only one copy of the Host-bound approval controls, including in a filtered review.
  return (
    <Show when={selected()} keyed fallback={
      <>
        <Show when={props.state.workspace?.access}>
          <Connections state={props.state} request={props.request} />
        </Show>
        <BuiltInApps state={props.state} request={props.request} review={item => setSelected(item)} />
      </>
    }>
      {app => (
        <column gap={12} minWidth={0} flexShrink={0}>
          <row gap={8} flexWrap={true}>
            <Action id="connections-back" compact onClick={back}>Back to apps</Action>
            <DestinationAction name={app.id} label={app.label} state={props.state} request={props.request} />
          </row>
          <Connections state={props.state} request={props.request} app={app} />
        </column>
      )}
    </Show>
  );
}

export function Apps(props: AppsProps) {
  return (
    <Show when={props.state.workspace?.managerAvailable && props.installedSearch} keyed fallback={
      <AppList state={props.state} request={props.request} />
    }>
      {search => (
        <column gap={12} minWidth={0} flexShrink={0}>
          <row>
            <Action id="apps-show-all" compact onClick={props.clearSearch}>Show all apps</Action>
          </row>
          <InstalledApps state={props.state} request={props.request} initialQuery={search.term} />
        </column>
      )}
    </Show>
  );
}
