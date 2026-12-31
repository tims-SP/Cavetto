// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
import { Heading, theme, type ShellNavigation, type Theme } from "./app.tsx";
import { registerMessages, t } from "./i18n.ts";

export const sections = [
  { id: "home", get label() { return t("Home"); } },
  { id: "apps", get label() { return t("Apps"); } },
  { id: "activity", get label() { return t("Activity"); } },
  { id: "control", get label() { return t("Control"); } },
  { id: "settings", get label() { return t("Settings"); } },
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
  digest?: string | null;
  access?: { capability: "storage.app" | "file.picker"; state: InstalledAccessState };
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
  capability: "collect" | "save";
  version: number;
  caller: string;
  provider: string;
  allowed: boolean;
  confirming: boolean;
}

interface Projection {
  section: (typeof sections)[number]["id"];
  platform: string;
  theme: Theme;
  locale?: string;
  controlPort?: number;
  packageImports?: readonly string[];
  packageReview?: {
    name: string; id: string; label: string; version: number; publisher: string;
    capabilities: readonly string[]; previousVersion?: number | null; repair?: boolean;
  } | null;
  sourceReleases?: readonly {
    tag: string; name: string; assets: readonly string[];
  }[];
  managerAvailable: boolean;
  managerOpen?: boolean;
  catalogLoading?: boolean;
  catalogIncomplete?: boolean;
  controlAvailable: boolean;
  installed: readonly Installed[];
  blockedConnection?: Connection["capability"] | null;
  access?: { available: boolean; unreadable: boolean; links: readonly Connection[] };
  apps: readonly Mounted[];
  tasks: readonly Task[] | null;
  activityWatch?: { selected: string | null; updated: boolean; error: boolean } | null;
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
  const named = platforms.get(platform);
  return [named ? t(named) : platform, session?.engine].filter(Boolean).join(" · ");
}

export function runtimeIdentity(app: Mounted) {
  if (app.generation) return t("Generation {generation}", { generation: app.generation });
  if (app.codeRevision) return t("Code revision {revision}", { revision: app.codeRevision });
  return undefined;
}

export function canOpenApplication(state: ShellState, id: string) {
  return !state.unavailable?.includes(id) && !state.disabled?.includes(id) && !state.failed?.includes(id)
    && state.workspace?.apps.some(app => app.name === id && app.running) === true;
}

export function runningSummary(apps: readonly Mounted[]) {
  const running = apps.filter(app => app.running).length;
  const shown = apps.filter(app => app.visible).length;
  if (apps.every(app => app.visible !== undefined)) {
    return t("{running} running · {shown} in layout", { running, shown });
  }
  return t("{running} running", { running });
}

export function providerVersion(app: Mounted | undefined) {
  if (!app) return t("Unavailable");
  if (app.version) return t("Version {version}", { version: app.version });
  return app.bundled ? t("Bundled") : t("Development");
}

registerMessages("zh-CN", {
  "Home": "首页",
  "Apps": "应用",
  "Activity": "活动",
  "Control": "控制",
  "Settings": "设置",
  "Linux": "Linux",
  "Windows": "Windows",
  "macOS": "macOS",
  "Android": "Android",
  "iOS": "iOS",
  "Web": "Web",
  "Generation {generation}": "代次 {generation}",
  "Code revision {revision}": "代码修订 {revision}",
  "{running} running · {shown} in layout": "{running} 个运行中 · {shown} 个在布局中",
  "{running} running": "{running} 个运行中",
  "Unavailable": "不可用",
  "Version {version}": "版本 {version}",
  "Bundled": "内置",
  "Development": "开发版本",
});
