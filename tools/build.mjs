import { build } from "esbuild";
import { buildApplication } from "./app-build.mjs";

const args = process.argv.slice(2);
const profileArg = args.find((a) => a.startsWith("--profile="))?.split("=")[1] || "release";
const targetArg = args.find((a) => a.startsWith("--target="))?.split("=")[1] || null;
const includeDemos = args.includes("--all");
if (!/^[a-zA-Z0-9_-]+$/.test(profileArg)) throw new Error("Invalid build profile");
const isRelease = profileArg === "release";

const baselineTargets = [
  ["solid", "apps/solid/main.tsx"],
];
const demoTargets = [
  ...["shell", "shell-deck", "feed-reader", "staging-board", "file-manager", "home", "images", "books", "video"].map(name =>
    [name, `apps/foundation/${name}.tsx`]),
  ["settings-solid", "apps/settings-solid/main.tsx"],
  ["settings-redux", "apps/settings-redux/main.tsx"],
  ["uikit-showcase", "apps/uikit-showcase/main.tsx"],
];

let selected = baselineTargets;
if (targetArg) {
  selected = [...baselineTargets, ...demoTargets].filter(([n]) => n === targetArg);
  if (!selected.length) throw new Error(`Unknown build target '${targetArg}'`);
} else if (includeDemos) {
  selected = [...baselineTargets, ...demoTargets];
}

for (const [name, entry] of selected) {
  await buildApplication({
    entry,
    output: isRelease ? "dist/" + name + ".js" : "dist/" + name + "." + profileArg + ".js",
    artifactId: name + ":" + profileArg,
    framework: name.replace(/^settings-/, ""),
    profile: profileArg,
    acceptedModules: ["apps/settings-redux/App.tsx"],
  });
}

await build({
  entryPoints: ["packages/cavetto-test-sdk/src/index.ts"],
  outfile: "packages/cavetto-test-sdk/index.mjs",
  bundle: false,
  format: "esm",
  platform: "node",
  target: "node22",
  logLevel: "silent",
});
