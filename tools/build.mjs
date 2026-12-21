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
const testTargets = [
  ["node-smoke", "tests/node/application.ts"],
  ["comptime-smoke", "tests/comptime/positive/main.tsx"],
  ["comptime-bad-ts", "tests/comptime/negative/dynamic.ts"],
  ["comptime-bad-tsx", "tests/comptime/negative/dynamic.tsx"],
  ["comptime-bad-forged", "tests/comptime/negative/forged.ts"],
  ["comptime-bad-mutated", "tests/comptime/negative/mutated.tsx"],
  ["comptime-bad-cross-forged", "tests/comptime/negative/cross-forged.ts"],
  ["comptime-bad-cross-mutated", "tests/comptime/negative/cross-mutated.tsx"],
  ["comptime-bad-direct-helper", "tests/comptime/negative/direct-helper.ts"],
];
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
const loaderFlags=args.filter(arg=>arg==="--node-loader"||arg.startsWith("--node-loader="));
if(loaderFlags.some(arg=>!arg.startsWith("--node-loader=./"))) {
  throw new Error("Expected --node-loader=./path flag");
}
if(loaderFlags.length && (webNode || !compat || (nodeTargets?.size ?? selected.length)!==1)){
  throw new Error("Loader hooks require exactly one native Node application");
}
const loader=loaderFlags.length
  ? await (await import("./node-compat/loader-build.cjs")).default.loaderBuild(loaderFlags.map(arg=>arg.slice(14)))
  : null;
const workers = Object.assign(Object.create(null),loader?.workers);
for (const entry of workerEntries) {
  if (!entry.startsWith("./") || Object.hasOwn(workers, entry)) throw new Error("Expected a unique ./worker path");
  workers[entry] = await compat.workerSource(entry);
}
const workerBanner = Object.keys(workers).length ? {js: "// cavetto-workers " + JSON.stringify(workers)
  .replaceAll("\u2028", "\\u2028").replaceAll("\u2029", "\\u2029")} : {};
const mainFlags = args.filter(arg => arg === "--node-main" || arg.startsWith("--node-main="));
if (mainFlags.some(arg => !arg.startsWith("--node-main=./"))) {
  throw new Error("Expected --node-main=./path flag");
}
const mainEntries = mainFlags.map(arg => arg.slice(12));
if (mainEntries.length && (webNode || !compat || (nodeTargets?.size ?? selected.length) !== 1)) {
  throw new Error("Node main entries require exactly one native Node application");
}
const mainBannerText = mainEntries.length ? await compat.mainBanner(mainEntries,loader?.factoryPlugin) : "";
const banner = workerBanner.js && mainBannerText
  ? {js: workerBanner.js + "\n" + mainBannerText}
  : mainBannerText ? {js: mainBannerText} : workerBanner;
for (const [name, entry] of selected) {
  await buildApplication({
    entry,
    output: isRelease ? "dist/" + name + ".js" : "dist/" + name + "." + profileArg + ".js",
    artifactId: name + ":" + profileArg,
    framework: name.replace(/^settings-/, ""),
    profile: profileArg,
    trustedComptime: true,
    node: compat && (!nodeTargets || nodeTargets.has(name))
      ? {
          plugin: record => compat.applicationPlugin(webNode, record),
          loader: loader ? record => loader.factoryPlugin("", record) : undefined,
          banner,
        }
      : undefined,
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
