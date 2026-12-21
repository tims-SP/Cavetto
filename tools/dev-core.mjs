#!/usr/bin/env node
// @ts-check
import { nodeOptions } from "./node-options.mjs";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

/** @param {string} program @param {string[]} args */
function run(program, args) {
  const child = spawnSync(program, args, { stdio: "inherit" });
  if (child.error) throw child.error;
  if (child.status !== 0) process.exit(child.status ?? 1);
}

/** @param {string[]} argv */
export function nativePlan(argv) {
  const { options, targets } = nodeOptions(argv);
  const workers = argv.filter(arg => arg.startsWith("--node-worker="));
  if (workers.length && targets?.size !== 1) throw Error("Workers require one native Node target");
  const entries = argv.filter(arg => /^--node-(main|loader)(=|$)/.test(arg));
  if (entries.length && targets?.size !== 1) throw Error("Node entries require one native Node target");
  const nodeFlags = [...options, ...workers, ...entries];
  const args = argv.filter(arg => arg !== "--control" && !nodeFlags.includes(arg));
  /** @param {string} key */
  function option(key) {
    const index = args.findIndex(arg => arg === key || arg.startsWith(key + "="));
    if (index < 0) return undefined;
    const arg = args[index];
    const value = arg === key ? args[index + 1] : arg?.slice(key.length + 1);
    if (!value || value.startsWith("--")) throw new Error("Missing value for " + key);
    return value;
  }

  const project = option("--project");
  if (project) {
    if (nodeFlags.length) throw Error("Node flags require a bundled application");
    const rest = args.filter(arg => arg !== "--no-watch" && arg !== "--tls");
    if (!(rest.length === 1 && rest[0] === "--project=" + project) &&
        !(rest.length === 2 && rest[0] === "--project" && rest[1] === project)) {
      throw new Error("Use --project PATH with optional --no-watch or --tls only");
    }
    if (!existsSync(path.join(project, "cavetto.json"))) throw new Error("Missing cavetto.json in " + project);
    return { project: path.resolve(project), noWatch: args.includes("--no-watch"),
      tls: args.includes("--tls"), control: true };
  }

  /** @type {string[]} */
  const defaults = [];
  /** @param {string} key @param {string} value */
  function fallback(key, value) {
    if (!option(key)) defaults.push(key, value);
  }

  const control = argv.includes("--control");
  const installed = option("--installation");
  const bundle = option("--bundle");
  const foundation = !!installed || !!option("--feed") || option("--framework") === "foundation" || !bundle;
  if (installed && nodeFlags.length) throw Error("Signed Foundation packages do not support Node");
  if (bundle && foundation && nodeFlags.length) throw Error("Use Node selection when building Foundation");
  let profile = option("--profile");
  let selection = options[0];
  if (foundation) {
    profile ??= "release";
    fallback("--feed", "apps/foundation/welcome.xml");
    fallback("--framework", "foundation");
    if (!installed) fallback("--bundle", profile === "release" ? "dist/shell.js" : "dist/shell." + profile + ".js");
  } else {
    // An explicit standalone bundle must never be rebuilt or routed through
    // the Foundation feed loader. The host verifies the bytes and permissions.
    const manifest = JSON.parse(readFileSync(bundle + ".manifest.json", "utf8"));
    profile ??= manifest.build_profile === "debug" || (selection && manifest.build_profile === "dev")
      ? manifest.build_profile : "release";
    if (selection) {
      const id = typeof manifest.artifact_id === "string" && /^([a-zA-Z0-9_-]+):(debug|dev|release)$/.exec(manifest.artifact_id);
      const name = id && id[1];
      if (!name || manifest.node_compat !== true || id[2] !== profile ||
          (manifest.build_profile !== undefined && manifest.build_profile !== profile) ||
          (targets && (targets.size !== 1 || !targets.has(name)))) {
        throw Error("Node selection does not match the prebuilt application");
      }
      // Pin even a bare opt-in to the application inspected before compilation.
      selection = "--node-compat=" + name;
    }
    fallback("--framework", typeof manifest.framework === "string" ? manifest.framework : "solid");
  }
  if (selection) defaults.push(selection);
  fallback("--profile", profile);
  if (!installed) fallback("--data-dir", foundation ? ".cavetto/core" : ".cavetto/apps");
  if (control) {
    fallback("--listen", "127.0.0.1:0");
    fallback("--ready-file", ".cavetto/runtime-ready.json");
  }
  if (bundle && entries.length) throw Error("Node entries must be bundled before installation");
  if (bundle && workers.length) {
    throw Error("Worker entries must be bundled before installation");
  }
  return { control, nodeFlags, buildProfile: !bundle && !installed ? profile : null, hostArgs: [...defaults, ...args] };
}

/** @param {string[]} argv */
async function main(argv) {
  const plan = nativePlan(argv);
  if (plan.buildProfile) run(process.execPath, ["tools/build.mjs", "--foundation", "--profile=" + plan.buildProfile, ...plan.nodeFlags]);
  else if (plan.nodeFlags?.length) run(process.execPath, ["tools/node-compat/build.cjs", "--bootstrap-only"]);
  const binaries = ["build", "--locked", "-p", "cavetto-dev-host", "--bin", "cavetto-dev-host"];
  if (plan.nodeFlags?.length) binaries.push("--features", "cavetto-dev-host/node-compat");
  if (plan.control) binaries.push("-p", "cavetto-dev-cli", "--bin", "cavetto-dev");
  run("cargo", binaries);
  const binDir = path.resolve(process.env.CARGO_TARGET_DIR || "target", "debug");
  if (plan.project) {
    const { launchProject } = await import("./project-dev.mjs");
    await launchProject({ project: plan.project, binDir, web: false, noWatch: plan.noWatch, tls: plan.tls });
  } else if (plan.hostArgs) {
    mkdirSync(".cavetto", { recursive: true, mode: 0o700 });
    const host = process.platform === "win32" ? "cavetto-dev-host.exe" : "cavetto-dev-host";
    run(path.join(binDir, host), plan.hostArgs);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2)).catch(error => {
    console.error("Cannot start Cavetto:", error.message);
    process.exitCode = 1;
  });
}
