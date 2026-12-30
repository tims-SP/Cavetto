// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createMemo, createSignal, flush, For, onCleanup, Show, untrack } from "solid-js";
import { Input } from "../../packages/ui-kit/solid/index.js";
import { WorkspaceAction as Action, applications, DestinationAction, Heading, searchKey, theme } from "./app.tsx";
import { Box, canOpenApplication, connectionStatus, providerVersion, runtimeIdentity, saveChoice, type Connection, type PaneProps } from "./workspace-ui.tsx";

export interface AppsProps extends PaneProps {
  installedSearch: { term: string } | null;
  clearSearch: () => void;
}

type Installed = NonNullable<PaneProps["state"]["workspace"]>["installed"][number];

function sameRelease(selected: Installed, current: Installed) {
  return selected.id === current.id && selected.version === current.version
    && selected.publisher === current.publisher && selected.digest === current.digest;
}

function releaseChanges(selected: Installed, current: Installed) {
  const lines: string[] = [];
  if (selected.version !== current.version) lines.push(`Version · v${selected.version} → v${current.version}`);
  if (selected.publisher !== current.publisher) {
    lines.push(!current.publisher ? "Publisher key unavailable" :
      selected.publisher ? "Publisher key changed" : "Publisher key now available");
  }
  if (selected.digest !== current.digest) {
    lines.push(!current.digest ? "Package digest unavailable" :
      selected.digest ? "Package digest changed" : "Package digest now available");
  }
  const before = selected.capabilities;
  const after = current.capabilities;
  if (!before || !after || !selected.publisher || !selected.digest || !current.publisher || !current.digest) {
    lines.push("Declared capabilities cannot be compared.");
  } else {
    const added = after.filter(id => !before.includes(id));
    const removed = before.filter(id => !after.includes(id));
    if (added.length) lines.push("Newly declared · " + added.join(", "));
    if (removed.length) lines.push("No longer declared · " + removed.join(", "));
    if (!added.length && !removed.length) lines.push("Declared capabilities are unchanged.");
  }
  return lines.join("\n");
}

function InstalledApps(props: PaneProps & { initialQuery?: string }) {
  const [query, setQuery] = createSignal(untrack(() => props.initialQuery ?? ""));
  // Keep the inspected release while the native manager changes the live catalog.
  // Running and enabled are properties of the installation, not the signed package.
  const [details, setDetails] = createSignal<{ app: Installed; focused: boolean }>();
  const focused = () => details()?.focused ? details()?.app : undefined;
  const installed = () => props.state.workspace?.installed ?? [];
  const canClearSearch = () => {
    const workspace = props.state.workspace;
    return workspace?.section === "apps" && workspace.managerAvailable && props.initialQuery === undefined
      && installed().length > 0 && !focused() && query().trim().length > 0;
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
          Package management is unavailable in this session.
        </label>
      </Show>
      <Show when={props.state.workspace?.catalogLoading}>
        <label id="apps-loading" role="status" color={theme().muted}>Checking installed apps…</label>
      </Show>
      <Show when={props.state.workspace?.catalogIncomplete}>
        <label id="apps-incomplete" role="alert" width="full" color={theme().warn}>
          Some apps could not be read or verified. Check access to your profile and reopen Apps.
          Only verified entries are shown.
        </label>
      </Show>
      <Show when={!installed().length && !props.state.workspace?.catalogLoading
        && !props.state.workspace?.catalogIncomplete}>
        <label id="apps-empty" width="full" color={theme().muted}>
          {props.state.workspace?.managerAvailable
            ? "No additional apps installed."
            : "Open the Cavetto desktop app to check installed packages."}
        </label>
      </Show>
      <Show when={details()?.focused && details()} keyed>
        {selection => (
          <column minWidth={0} gap={6}>
            <row>
              <Action id="apps-back" compact onClick={() => {
                flush();
                if (details() === selection) setDetails(undefined);
              }}>Back to results</Action>
            </row>
            <label id="apps-focus" width="full" color={theme().ink} fontSize={14}>
              {"Selected · " + selection.app.id + " · v" + selection.app.version}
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
          <Show when={canClearSearch() && query()} keyed>
            {term => {
              let live = true;
              onCleanup(() => { live = false; });
              return (
                <row>
                  <Action id="apps-clear-search" compact onClick={() => {
                    flush();
                    if (live && query() === term && canClearSearch()) setQuery("");
                  }}>Clear search</Action>
                </row>
              );
            }}
          </Show>
        </Show>
        <Show when={!focused() && !matching().length && !props.state.workspace?.catalogLoading}>
          <label id="apps-no-match" color={theme().muted}>No matching apps.</label>
        </Show>
        <For each={matching()}>
          {(index: number) => {
            const app = () => installed()[index];
            // Keep the public slot, but retire its listeners when a different release takes it.
            const release = createMemo(app, {
              equals: (before, current) => before === current || !!(before && current && sameRelease(before, current)),
            });
            // An input or catalog update may precede this queued click by
            // one tick. Recheck the rendered slot without remounting it.
            let live = true;
            onCleanup(() => { live = false; });
            function currentRow(owner: Installed) {
              flush();
              return live && props.state.workspace?.section === "apps" &&
                matching().includes(index) && release() === owner;
            }
            const expanded = () => {
              const current = app();
              const selected = details()?.app;
              return !!(current && selected && sameRelease(selected, current));
            };
            const changed = () => !!focused() && !expanded();
            const changes = createMemo(() => {
              const selected = focused();
              const current = app();
              if (selected && current && selected.id === current.id && changed() &&
                  !props.state.workspace?.catalogLoading) return releaseChanges(selected, current);
            });
            const canLaunch = () => !changed() && !props.state.workspace?.catalogLoading && !app()?.running
              && app()?.enabled && !!app()?.publisher && !!app()?.digest;
            const canInspect = () => !focused() || (changes() && app()?.publisher && app()?.digest);
            const canFocus = () => !focused() && props.state.workspace?.managerAvailable &&
              app()?.publisher && app()?.digest;
            const row = (owner: Installed) => (
              <column minWidth={0} gap={8}>
                <row gap={8} align="center" flexWrap={true}>
                  <column flexGrow={1} flexShrink={1} width={225} minWidth={0} gap={4}>
                    <Heading level={3}>{app()?.label}</Heading>
                    <label color={theme().muted} fontSize={13}>{app()?.id + " · v" + app()?.version}</label>
                  </column>
                  <Show when={canInspect()}>
                    <Action id={"apps-info-" + index} compact onClick={() => {
                      if (!currentRow(owner) || !canInspect()) return;
                      setDetails(expanded() ? undefined : { app: owner, focused: !!focused() });
                    }}>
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
                    <Action id={"apps-launch-" + index} compact primary onClick={() => {
                      if (currentRow(owner) && canLaunch()) props.request("launch_installed", { id: owner.id });
                    }}>Open</Action>
                  </Show>
                </row>
                <Show when={changes()}>{summary => (
                  <label id={"apps-changes-" + index} width="full" fontSize={13} color={theme().ink}>
                    {summary()}
                  </label>
                )}</Show>
                <Show when={expanded()}>
                  <column id={"apps-details-" + index} minWidth={0} gap={8} padding={12} radius={10}
                    background={theme().group}>
                    <Show when={canFocus()}>
                      <row>
                        <Action id={"apps-focus-" + index} compact onClick={() => {
                          if (currentRow(owner) && expanded() && canFocus()) setDetails({ app: owner, focused: true });
                        }}>Focus on this app</Action>
                      </row>
                    </Show>
                    <Heading level={3}>Declared capabilities</Heading>
                    <label id={"apps-capabilities-" + index} fontSize={13} color={theme().ink}>
                      {app()?.capabilities?.join(", ") || (app()?.capabilities ? "None" : "No manifest available.")}
                    </label>
                    <Show when={app()?.capabilities?.includes("storage.app")}>
                      <label id={"apps-storage-access-" + index} width="full" fontSize={13} color={theme().muted}>
                        Unless denied, this app can use its private storage on launch, including retained data.
                        This does not include Home files.
                      </label>
                    </Show>
                    <Show when={app()?.capabilities?.includes("file.picker")}>
                      <label id={"apps-picker-access-" + index} width="full" fontSize={13} color={theme().muted}>
                        {props.state.workspace?.platform === "web"
                          ? app()?.canPickFeed
                            ? "Allow feed requests in Settings → Privacy & security. You choose one RSS or Atom file (up to 2 MiB) each time. Only the text is shared."
                            : "Feed requests for installed apps are unavailable on the web."
                          : "This app can ask you to select one RSS or Atom file (up to 2 MiB) in the system dialog. "
                            + "You choose each time. The app receives the text without the file name or path."}
                      </label>
                    </Show>
                    <Show when={app()?.capabilities?.some(cap => cap !== "storage.app" && cap !== "file.picker")}>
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
            return <Show when={release()} keyed>{row}</Show>;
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

function connections(state: PaneProps["state"]) {
  const access = state.workspace?.access;
  if (!access) return [];
  if (access.unreadable) return access.links.filter(link => link.capability === "board_edit");
  const saves = access.links.filter(link => link.capability === "save");
  const nonSave = (link: Connection) => link.capability === "collect"
    || link.capability === "books_collect" || link.capability === "board_edit";
  const offers = saves.filter(link => link.version === 1 && link.caller === "staging-board"
    && link.provider && saveChoice(link));
  if (offers.length) {
    // Ambiguous wire identities or indistinguishable labels cannot support
    // an informed choice. Keep the other offers, if any.
    const counts = new Map<string, number>();
    const names = new Map<string, number>();
    for (const offer of offers) {
      const key = saveChoice(offer)!.join(",");
      counts.set(key, (counts.get(key) ?? 0) + 1);
      names.set(offer.provider, (names.get(offer.provider) ?? 0) + 1);
    }
    const eligible = offers.filter(offer => counts.get(saveChoice(offer)!.join(",")) === 1
      && names.get(offer.provider) === 1
      && (offer.provider !== "file-manager" || canOpenApplication(state, "files")));
    return access.links.filter(link => nonSave(link) || eligible.includes(link));
  }
  const [save] = saves;
  if (saves.length === 1 && save?.version === 1 && !("choice" in save)
    && save.caller === "staging-board" && save.provider === "file-manager") return access.links;
  return access.links.filter(nonSave);
}

function Connections(props: PaneProps & { app?: BuiltIn }) {
  let mounted = true;
  onCleanup(() => { mounted = false; });
  const access = () => props.state.workspace?.access;
  const links = createMemo(() => connections(props.state));
  const retry = () => {
    const current = access();
    return current && !current.unreadable && !current.available ? current.retryRevoke : null;
  };
  const sharing = () => links().some(link => (link.capability === "collect" || link.capability === "books_collect") && link.allowed);
  const scopedLinks = createMemo(() => links().filter(link => !props.app || related(link, props.app.id)));
  const choices = createMemo(() => scopedLinks().filter(link => link.capability === "save"));
  const [selected, setSelected] = createSignal<{ choice: string; allowed: boolean } | undefined>(previous => {
    const offers = choices();
    if (!previous) return undefined;
    const current = offers.find(link => saveChoice(link)?.join(",") === previous.choice);
    // A live offer can retain its token when its grant is revoked.
    if (!current || (previous.allowed && !current.allowed)) return undefined;
    return current.allowed === previous.allowed ? previous : { ...previous, allowed: current.allowed };
  });
  const reviews = () => access()?.links.filter(link => link.capability === "save" && link.confirming) ?? [];
  const activeSave = createMemo(() => {
    const pending = reviews();
    if (pending.length) return pending.length === 1
      ? choices().find(link => link === pending[0])
      : undefined;
    if (retry() === "save" && access()?.links.filter(link => link.capability === "save").length !== 1) return undefined;
    const current = choices();
    if (current.length === 1) return current[0];
    const approved = current.filter(link => link.allowed);
    return current.find(link => saveChoice(link)?.join(",") === selected()?.choice)
      ?? (approved.length === 1 ? approved[0] : undefined);
  });
  const visibleLinks = createMemo(() => scopedLinks().filter(link => link.capability !== "save" || link === activeSave()));
  function select(offer: Connection) {
    flush();
    if (!mounted || !access()?.available || reviews().length
      || offer.available === false || !choices().includes(offer)) return;
    const choice = saveChoice(offer);
    if (choice) setSelected({ choice: choice.join(","), allowed: offer.allowed });
  }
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
      <Show when={choices().length > 1}>
        <column gap={8} minWidth={0}>
          <Heading level={3}>Choose a Save provider</Heading>
          <For each={choices()}>
            {(offer, index) => (
              <Action id={"provider-save-choice-" + index()} compact
                primary={activeSave() === offer}
                disabled={!access()?.available || reviews().length > 0 || offer.available === false}
                onClick={() => select(offer)}>
                {"Choose " + (offer.provider === "file-manager" ? "Files" : offer.provider)}
              </Action>
            )}
          </For>
        </column>
      </Show>
      <For each={visibleLinks()}>
        {(link: Connection) => {
          let live = true;
          onCleanup(() => { live = false; });
          const collect = link.capability !== "save";
          const books = link.capability === "books_collect";
          const editing = link.capability === "board_edit";
          const failedEdit = editing && link.revokeFailed;
          const canChange = () => !failedEdit && link.available !== false && (editing || access()?.available);
          const prefix = "provider-" + link.capability + "-";
          const choice = saveChoice(link);
          const recipient = link.provider === "file-manager" ? "Files" : link.provider;
          // The running Files slot may belong to a previously selected offer.
          const releaseVersion = "releaseVersion" in link ? link.releaseVersion : undefined;
          const generation = "generation" in link ? link.generation : undefined;
          const mountedFiles = choice && link.provider === "file-manager";
          function revokeLabel() {
            if (link.allowed) {
              const unique = collect || access()?.links.filter(row => row.capability === "save" && row.allowed).length === 1;
              return canChange() && !link.confirming && unique && "Revoke";
            }
            if (failedEdit || retry() === link.capability) return "Retry revocation";
            return access()?.builtin && link.revokeSaved && !link.confirming && "Revoke saved access";
          }
          let decided = false;
          function decide() {
            // A second press in this review must not replace the queued decision.
            if (!choice) return true;
            if (decided) return false;
            decided = true;
            return true;
          }
          function ask(change: "allow" | "confirm" | "revoke") {
            flush();
            if (!mounted || !live || !visibleLinks().includes(link)) return;
            if (change === "revoke") {
              if (!revokeLabel()) return;
            } else if (!canChange() || link.allowed || (change === "confirm" ? !link.confirming : link.confirming)) return;
            if (change === "confirm" && !decide()) return;
            props.request("provider_access", {
              capability: link.capability,
              change: change === "allow" && choice ? { select: choice } : change,
            });
          }
          return (
            <column minWidth={0} gap={8}>
              <row gap={8} align="center" flexWrap={true}>
                <column width={300} minWidth={0} flexGrow={1} flexShrink={1} gap={4}>
                  <Heading level={3}>{editing ? "Board article editing" : books ? "Books to Board" : collect ? "Reader to Board" : "Board to " + recipient}</Heading>
                  <Show when={!collect}
                    fallback={
                      <label color={theme().muted} fontSize={13}>
                        {editing ? "Private Board storage" : link.caller + " → " + link.provider + " · " + link.capability + " v" + link.version}
                      </label>
                    }>
                    <label id="provider-save-recipient" width="full" color={theme().ink} fontSize={13}>
                      {["Save v" + link.version, link.provider,
                        typeof releaseVersion === "number" && Number.isSafeInteger(releaseVersion) && releaseVersion >= 0
                          ? "Version " + releaseVersion : undefined,
                        typeof generation === "string" && generation ? "Generation " + generation : undefined,
                      ].filter(Boolean).join(" · ")}
                    </label>
                  </Show>
                </column>
                <label id={prefix + "status"} color={theme().ink} fontSize={13}>
                  {connectionStatus(link)}
                </label>
                <Show when={revokeLabel()} keyed>
                  {label => <Action id={prefix + "revoke"} compact danger onClick={() => ask("revoke")}>{label}</Action>}
                </Show>
                <Show when={canChange() && !link.confirming && !link.allowed}>
                  <Action id={prefix + "allow"} compact onClick={() => ask("allow")}>
                    {choice ? "Review " + recipient : "Review access"}
                  </Action>
                </Show>
              </row>
              <Show when={failedEdit}>
                <label role="alert" width="full" color={theme().bad}>
                  Revocation not saved. Restarting may restore editing access.
                </label>
              </Show>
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
              <Show when={canChange() && link.confirming && !link.allowed}>
                <column id={prefix + "review"} minWidth={0} padding={12} gap={10} radius={10} background={theme().group}>
                  <label color={theme().ink}>
                    {editing ? "Allow Board to read the selected article and save edited copies in its private storage?" : books ? "Allow Board to read the excerpts you send from Books, including source titles, chapters, passages and text?" : collect
                      ? "Allow Board to read the articles you add from Reader, including their titles and text?"
                      : "Allow " + recipient + " to receive the selected article or source excerpt from Board after you choose a save location?"}
                  </label>
                  <label color={theme().muted} fontSize={13}>
                    {access()?.builtin ? "Access applies to these verified built-in releases. Revoking it does not delete existing files." : "Access applies to these installed versions. Revoking it does not delete existing files."}
                  </label>
                  <row gap={8} flexWrap={true}>
                    <Action id={prefix + "cancel"} onClick={() => {
                      flush();
                      if (mounted && live && visibleLinks().includes(link) && canChange() && link.confirming && decide()) {
                        props.request("dismiss_provider_access");
                      }
                    }}>Cancel</Action>
                    <Action id={prefix + "confirm"} primary onClick={() => ask("confirm")}>
                      {editing ? "Allow editing" : collect ? "Allow sharing" : "Allow saving"}
                    </Action>
                  </row>
                </column>
              </Show>
            </column>
          );
        }}
      </For>
      <Show when={!access()?.available && !access()?.unreadable && !retry() && !visibleLinks().some(link => link.revokeSaved)}>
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
                            {link.capability + " · " + connectionStatus(link)}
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
