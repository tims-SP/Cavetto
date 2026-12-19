#!/usr/bin/env node
// @ts-check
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
  const args = argv.filter(arg => arg !== "--control");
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
  let profile = option("--profile");
  if (foundation) {
    profile ??= "release";
    fallback("--feed", "apps/foundation/welcome.xml");
    fallback("--framework", "foundation");
    if (!installed) fallback("--bundle", profile === "release" ? "dist/shell.js" : "dist/shell." + profile + ".js");
  } else {
    // An explicit standalone bundle must never be rebuilt or routed through
    // the Foundation feed loader. The host verifies the bytes and permissions.
    const manifest = JSON.parse(readFileSync(bundle + ".manifest.json", "utf8"));
    profile ??= manifest.build_profile === "debug" ? "debug" : "release";
    fallback("--framework", typeof manifest.framework === "string" ? manifest.framework : "solid");
  }
  fallback("--profile", profile);
  if (!installed) fallback("--data-dir", foundation ? ".cavetto/core" : ".cavetto/apps");
  if (control) {
    fallback("--listen", "127.0.0.1:0");
    fallback("--ready-file", ".cavetto/runtime-ready.json");
  }
  return { control, buildProfile: !bundle && !installed ? profile : null, hostArgs: [...defaults, ...args] };
}

/** @param {string[]} argv */
async function main(argv) {
  const plan = nativePlan(argv);
  if (plan.buildProfile) run(process.execPath, ["tools/build.mjs", "--all", "--profile=" + plan.buildProfile]);
  const python = process.platform === "win32" ? "python" : "python3";
  run(python, ["tools/prepare_gpui_source.py", ...(!existsSync(".zed-source/.git") ? ["--fetch"] : []), "--profile", "android"]);
  const binaries = ["build", "--locked", "-p", "cavetto-dev-host", "--bin", "cavetto-dev-host"];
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
