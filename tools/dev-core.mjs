#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import path from "node:path";

function run(program, args) {
  const child = spawnSync(program, args, {stdio: "inherit"});
  if (child.error) throw child.error;
  if (child.status !== 0) process.exit(child.status ?? 1);
}

const control = process.argv.includes("--control");
const flags = process.argv.slice(2);
const nodeFlags = flags.filter(arg => arg === "--node-compat" || arg.startsWith("--node-compat=") || arg.startsWith("--node-worker=") || arg.startsWith("--node-main="));
const args = flags.filter(arg => arg !== "--control" && !nodeFlags.includes(arg));
const options = [];
function fallback(key, value) {
  if (!args.some(arg => arg === key || arg.startsWith(key + "="))) options.push(key, value);
}

mkdirSync(".cavetto", {recursive: true});
fallback("--feed", "apps/foundation/welcome.xml");
const installed = args.some(arg => arg === "--installation" || arg.startsWith("--installation="));
if (installed && nodeFlags.some(arg => arg.startsWith("--node-main="))) {
  throw new Error("Main entries must be bundled before installation");
}
if (installed && nodeFlags.some(arg => arg.startsWith("--node-worker="))) {
  throw new Error("Worker entries must be bundled before installation");
}
if (!installed) fallback("--data-dir", ".cavetto/core");
if (control) {
  fallback("--listen", "127.0.0.1:0");
  fallback("--ready-file", ".cavetto/runtime-ready.json");
}
fallback("--framework", "foundation");
fallback("--profile", "release");
fallback("--bundle", "dist/shell.js");
const profile = args.find(arg => arg.startsWith("--profile="))?.slice(10)
  ?? (args.includes("--profile") ? args[args.indexOf("--profile")+1] : "release");
if (!installed) run(process.execPath, ["tools/build.mjs", "--all", "--profile=" + profile, ...nodeFlags]);
else if (nodeFlags.length) run(process.execPath, ["tools/node-compat/build.cjs", "--bootstrap-only"]);
const python = process.platform === "win32" ? "python" : "python3";
run(python, ["tools/prepare_gpui_source.py", ...(!existsSync(".zed-source/.git") ? ["--fetch"] : []), "--profile", "android"]);
if (control) run("cargo", ["build", "--locked", "-p", "cavetto-dev-cli"]);
run("cargo", ["build", "--locked", "-p", "cavetto-dev-host", "--bin", "cavetto-dev-host",
  ...(nodeFlags.length ? ["--features", "node-compat"] : [])]);
const host = process.platform === "win32" ? "cavetto-dev-host.exe" : "cavetto-dev-host";
run(path.join(process.env.CARGO_TARGET_DIR || "target", "debug", host), [...options, ...args]);
