// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { createMemo, createSignal, For, Show, untrack } from "solid-js";
import { Input } from "../../packages/ui-kit/solid/index.js";
import { Action, applications, DestinationAction, Heading, searchKey, theme } from "./app.tsx";
import { Box, providerVersion, runtimeIdentity, type Connection, type PaneProps } from "./workspace-ui.tsx";

export interface AppsProps extends PaneProps {
  installedSearch: { term: string } | null;
  clearSearch: () => void;
}

function InstalledApps(props: PaneProps & { initialQuery?: string }) {
  const [query, setQuery] = createSignal(untrack(() => props.initialQuery ?? ""));
  const [details, setDetails] = createSignal("");
  const installed = () => props.state.workspace?.installed ?? [];
  const matching = createMemo(() => {
    const term = searchKey(query().trim());
    // Preserve catalog positions. Launch gestures are tied to these IDs by Host.
    return installed().map((_, index) => index).filter(index => {
      const app = installed()[index];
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
      <Show when={installed().length}>
        <Input id="apps-search" theme={theme().name} name="Find installed apps"
          placeholder="Find by name, app ID or capability"
          value={query()} onInput={value => setQuery(value)} />
        <Show when={!matching().length}>
          <label id="apps-no-match" color={theme().muted}>No matching apps.</label>
        </Show>
        <For each={matching()}>
          {(index: number) => {
            const app = () => installed()[index];
            const expanded = () => details() === app()?.id;
            const canLaunch = () => !props.state.workspace?.catalogLoading && !app()?.running
              && app()?.enabled && !!app()?.publisher && !!app()?.digest;
            return (
              <column minWidth={0} gap={8}>
                <row gap={8} align="center" flexWrap={true}>
                  <column flexGrow={1} flexShrink={1} width={225} minWidth={0} gap={4}>
                    <Heading level={3}>{app()?.label}</Heading>
                    <label color={theme().muted} fontSize={13}>{app()?.id + " · v" + app()?.version}</label>
                  </column>
                  <Action id={"apps-info-" + index} compact onClick={() =>
                    setDetails(expanded() ? "" : app()?.id ?? "")}>{expanded() ? "Close" : "Details"}</Action>
                  <Show when={canLaunch()} fallback={
                    <label id={"apps-status-" + index} role="status" color={app()?.running ? theme().ink : theme().warn}>
                      {app()?.running ? "Running in this workspace"
                        : props.state.workspace?.catalogLoading ? "Checking"
                        : !app()?.enabled ? "Disabled" : !app()?.publisher ? "Publisher unverified" : "Package unverified"}
                    </label>
                  }>
                    <Action id={"apps-launch-" + index} compact primary onClick={() =>
                      props.request("launch_installed", { id: app()?.id })}>Open</Action>
                  </Show>
                </row>
                <Show when={expanded()}>
                  <column id={"apps-details-" + index} minWidth={0} gap={8} padding={12} radius={10}
                    background={theme().group}>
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
                        This app can ask you to select one RSS or Atom file (up to 2 MiB) in the system dialog.
                        You choose each time. The app receives the text without the file name or path.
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
          }}
        </For>
      </Show>
    </Box>
  );
}

function Connections(props: PaneProps) {
  const access = () => props.state.workspace?.access;
  return (
    <Box title="App connections">
      <Show when={access()?.unreadable}>
        <label id="provider-access-error" role="alert" color={theme().bad}>
          Connections are paused. Check profile access before reopening Cavetto.
        </label>
      </Show>
      <For each={access()?.links || []}>
        {(link: Connection) => {
          const collect = link.capability === "collect";
          const prefix = "provider-" + link.capability + "-";
          const ask = (change: "allow" | "confirm" | "revoke") =>
            props.request("provider_access", { capability: link.capability, change });
          return (
            <column minWidth={0} gap={8}>
              <row gap={8} align="center" flexWrap={true}>
                <column width={300} minWidth={0} flexGrow={1} flexShrink={1} gap={4}>
                  <Heading level={3}>{collect ? "Reader to Board" : "Board to Files"}</Heading>
                  <label color={theme().muted} fontSize={13}>
                    {link.caller + " → " + link.provider + " · " + link.capability + " v" + link.version}
                  </label>
                </column>
                <label id={prefix + "status"} color={theme().ink} fontSize={13}>
                  {link.allowed ? "Allowed" : "Not allowed"}
                </label>
                <Show when={access()?.available && !link.confirming}>
                  <Show when={link.allowed} fallback={
                    <Action id={prefix + "allow"} compact onClick={() => ask("allow")}>Review access</Action>
                  }>
                    <Action id={prefix + "revoke"} compact danger onClick={() => ask("revoke")}>Revoke</Action>
                  </Show>
                </Show>
              </row>
              <Show when={access()?.available && link.confirming && !link.allowed}>
                <column id={prefix + "review"} minWidth={0} padding={12} gap={10} radius={10} background={theme().group}>
                  <label color={theme().ink}>
                    {collect
                      ? "Allow Board to read the articles you add from Reader, including their titles and text?"
                      : "Allow Files to receive the selected article from Board after you choose a save location?"}
                  </label>
                  <label color={theme().muted} fontSize={13}>
                    Access applies to these installed versions. Revoking it does not delete existing files.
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
      <Show when={!access()?.available && !access()?.unreadable}>
        <label id="provider-access-readonly" color={theme().muted} fontSize={13}>
          Changing access requires a trusted desktop session.
        </label>
      </Show>
    </Box>
  );
}

function BuiltInApps(props: PaneProps) {
  const [expanded, setExpanded] = createSignal("");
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
                      <Show when={props.state.workspace?.access?.links}>
                        {links => (
                          <For each={links().filter(link => item.id === "board"
                            || (link.capability === "collect" && item.id === "reader")
                            || (link.capability === "save" && item.id === "files"))}>
                            {link => (
                              <label color={theme().muted} fontSize={13}>
                                {link.capability + " · " + (link.allowed ? "Allowed" : "Not allowed")}
                              </label>
                            )}
                          </For>
                        )}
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

export function Apps(props: AppsProps) {
  return (
    <Show when={props.state.workspace?.managerAvailable && props.installedSearch} keyed fallback={
      <>
        <Show when={props.state.workspace?.access}>
          <Connections state={props.state} request={props.request} />
        </Show>
        <BuiltInApps state={props.state} request={props.request} />
      </>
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
