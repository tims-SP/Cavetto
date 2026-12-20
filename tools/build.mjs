import { readFileSync } from "node:fs";
import { nodeOptions } from "./node-options.mjs";
import { build } from "esbuild";
import { buildApplication } from "./app-build.mjs";

const args = process.argv.slice(2);
const profileArg = args.find((a) => a.startsWith("--profile="))?.split("=")[1] || "release";
const targetArg = args.find((a) => a.startsWith("--target="))?.split("=")[1] || null;
const { options: [nodeFlag], targets: nodeTargets } = nodeOptions(args);
const includeDemos = args.includes("--all");
if (!/^[a-zA-Z0-9_-]+$/.test(profileArg)) throw new Error("Invalid build profile");
const isRelease = profileArg === "release";

const baselineTargets = [
  ["solid", "apps/solid/main.tsx"],
];
const foundationTargets = [
  "shell", "shell-deck", "feed-reader", "staging-board", "file-manager", "home", "images", "books", "video",
].map(name => [name, `apps/foundation/${name}.tsx`]);
const demoTargets = [
  ...foundationTargets,
  ["settings-solid", "apps/settings-solid/main.tsx"],
  ["settings-redux", "apps/settings-redux/main.tsx"],
  ["uikit-showcase", "apps/uikit-showcase/main.tsx"],
];

// Keep the integration fixture outside the default application list.
const testTargets = [["node-smoke", "tests/node/application.ts"]];
let selected = baselineTargets;
if (targetArg) {
  selected = [...baselineTargets, ...demoTargets, ...testTargets].filter(([n]) => n === targetArg);
  if (!selected.length) throw new Error(`Unknown build target '${targetArg}'`);
} else if (includeDemos) {
  selected = [...baselineTargets, ...demoTargets];
} else if (args.includes("--foundation")) {
  selected = foundationTargets;
}

// Web Preview can switch applications after launch. Update every consumer
// of an edit, including inactive apps in the menu. Unknown inputs or stale
// manifests require the same full debug build as initial startup.
const changed = args.find(arg => arg.startsWith("--changed="))?.slice("--changed=".length);
if (changed && includeDemos && !targetArg && !nodeFlag && profileArg === "debug") {
  try {
    const affected = selected.filter(([name, entry]) => {
      const file = "dist/" + name + ".debug.js.manifest.json";
      const manifest = JSON.parse(readFileSync(file, "utf8"));
      const inputs = manifest.modules.map(module => module.module_id);
      if (manifest.artifact_id !== name + ":debug" || !inputs.includes(entry)) {
        throw Error("Invalid build manifest for " + name);
      }
      return inputs.includes(changed);
    });
    if (affected.length) selected = affected;
  } catch {
    // The next build recreates missing and invalid manifests.
  }
}

if (nodeTargets) {
  for (const name of nodeTargets) {
    if (!selected.some(([id]) => id === name)) throw new Error("Unknown or unselected Node target: " + name);
  }
}
if (targetArg === "node-smoke" && !nodeFlag) throw new Error("node-smoke requires --node-compat");
const compat = nodeFlag ? (await import("./node-compat/build.cjs")).default : null;
const webNode = process.env.CAVETTO_NODE_WEB === "1";
if (compat) await compat.buildBootstrap(webNode);
const workerEntries = args.filter(arg => arg.startsWith("--node-worker=")).map(arg => arg.slice(14));
if (targetArg === "node-smoke") workerEntries.push("./tests/node/calculator.ts");
if (workerEntries.length && (webNode || !compat || (nodeTargets?.size ?? selected.length) !== 1)) {
  throw new Error("Workers require exactly one native Node application");
}
const workers = Object.create(null);
for (const entry of workerEntries) {
  if (!entry.startsWith("./") || Object.hasOwn(workers, entry)) throw new Error("Expected a unique ./worker path");
  workers[entry] = await compat.workerSource(entry);
}
const banner = workerEntries.length ? {js: "// cavetto-workers " + JSON.stringify(workers)
  .replaceAll("\u2028", "\\u2028").replaceAll("\u2029", "\\u2029")} : {};
for (const [name, entry] of selected) {
  await buildApplication({
    entry,
    output: isRelease ? "dist/" + name + ".js" : "dist/" + name + "." + profileArg + ".js",
    artifactId: name + ":" + profileArg,
    framework: name.replace(/^settings-/, ""),
    profile: profileArg,
    node: compat && (!nodeTargets || nodeTargets.has(name))
      ? { plugin: record => compat.applicationPlugin(webNode, record), banner } : undefined,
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
