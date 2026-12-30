// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { Heading, theme, type ShellNavigation, type Theme } from "./app.tsx";

export const sections = [
  { id: "home", label: "Home" },
  { id: "apps", label: "Apps" },
  { id: "activity", label: "Activity" },
  { id: "control", label: "Control" },
  { id: "settings", label: "Settings" },
] as const;

export type InstalledAccessState = "checking" | "unavailable" | "granted" | "denied" | "revoked"
  | "unsupported" | "not_requested" | "prompt_required";

interface Installed {
  id: string;
  label: string;
  version: number;
  enabled: boolean;
  running?: boolean;
  publisher: string | null;
  capabilities?: readonly string[];
  canPickFeed?: boolean;
  digest?: string | null;
  access?: { capability: "storage.app" | "file.picker"; state: InstalledAccessState };
}

export type InstalledRelease = Pick<Installed, "id" | "version" | "publisher" | "digest">;

export function sameRelease(before: InstalledRelease | undefined, current: InstalledRelease | undefined) {
  return before === current || !!(before && current && before.id === current.id && before.version === current.version
    && before.publisher === current.publisher && before.digest === current.digest);
}

export interface Mounted {
  name: string;
  version: number;
  bundled?: boolean;
  generation?: string;
  codeRevision?: string;
  running: boolean;
  visible?: boolean;
}

export interface Task {
  id: string;
  phase: string;
  bytes?: number;
  revision?: number;
  prepared?: number;
}

export interface Connection {
  capability: "collect" | "save" | "books_collect" | "board_edit";
  version: number;
  caller: string;
  provider: string;
  allowed: boolean;
  available?: boolean;
  confirming: boolean;
  revokeFailed?: boolean;
  revokeSaved?: boolean;
}

export function connectionStatus(link: Connection) {
  if (link.capability === "board_edit" && link.revokeFailed) return "Editing paused";
  if (link.revokeSaved) return "Saved access inactive";
  return link.allowed ? "Allowed" : "Not allowed";
}

// A selection refers to a live Host offer. Never derive it from a catalog
// ID, a display name or the order of registered providers.
export function saveChoice(link: Connection) {
  if (link.capability !== "save" || !("choice" in link)) return undefined;
  const choice = link.choice;
  return Array.isArray(choice) && choice.length === 32
    && choice.every(byte => Number.isInteger(byte) && byte >= 0 && byte <= 255) ? choice : undefined;
}

interface Projection {
  section: (typeof sections)[number]["id"];
  platform: string;
  theme: Theme;
  managerAvailable: boolean;
  managerOpen?: boolean;
  catalogLoading?: boolean;
  catalogIncomplete?: boolean;
  controlAvailable: boolean;
  installed: readonly Installed[];
  blockedConnection?: Connection["capability"] | null;
  access?: {
    available: boolean;
    unreadable: boolean;
    builtin?: boolean;
    retryAvailable?: boolean;
    retryRevoke?: Connection["capability"] | null;
    links: readonly Connection[];
  };
  apps: readonly Mounted[];
  tasks: readonly Task[] | null;
  saveHistoryLimited?: boolean;
  activityWatch?: { selected: string | null; updated: boolean; error: boolean; review?: string } | null;
  latestSave?: { status: string; bytes?: number } | null;
  revision: number;
  findRequest?: boolean;
  engine?: string;
  prefsError?: boolean;
}

export interface ShellState extends ShellNavigation {
  rail: boolean;
  skin: string;
  workspace?: Projection;
}

export interface PaneProps {
  state: ShellState;
  request: (action: string, data?: Record<string, unknown>) => void;
}

export function Box(props: { title: string; children?: unknown }) {
  return (
    <column minWidth={0} width="full" flexShrink={0} padding={14} gap={12} radius={12}
      background={theme().surface} borderColor={theme().line} borderWidth={1}>
      <Heading level={2}>{props.title}</Heading>
      {props.children}
    </column>
  );
}

const platforms = new Map([
  ["linux", "Linux"], ["windows", "Windows"], ["macos", "macOS"],
  ["android", "Android"], ["ios", "iOS"], ["web", "Web"],
]);

export function runtimeLabel(session?: ShellState["workspace"]) {
  const platform = session?.platform || "";
  return [platforms.get(platform) || platform, session?.engine].filter(Boolean).join(" · ");
}

export function runtimeIdentity(app: Mounted) {
  if (app.generation) return "Generation " + app.generation;
  if (app.codeRevision) return "Code revision " + app.codeRevision;
  return undefined;
}

export function canOpenApplication(state: ShellState, id: string) {
  return !state.unavailable?.includes(id) && !state.disabled?.includes(id) && !state.failed?.includes(id)
    && state.workspace?.apps.some(app => app.name === id && app.running) === true;
}

export function runningSummary(apps: readonly Mounted[]) {
  const running = apps.filter(app => app.running).length;
  const shown = apps.filter(app => app.visible).length;
  return running + " running" + (apps.every(app => app.visible !== undefined) ? " · " + shown + " in layout" : "");
}

export function providerVersion(app: Mounted | undefined) {
  if (!app) return "Unavailable";
  if (app.version) return "Version " + app.version;
  return app.bundled ? "Bundled" : "Development";
}
