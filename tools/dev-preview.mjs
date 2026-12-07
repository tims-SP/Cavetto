#!/usr/bin/env node
/**
 * One-command Web Preview & `cavetto-dev` CLI iteration launcher.
 * - Ensures `pkg/cavetto_gpui_web_host_bg.wasm` + debug JS bundles exist
 * - Starts `cavetto-web-bridge` publishing `.cavetto/runtime-ready.json`
 * - Watches `apps/`, `packages/ui-kit/`, `renderers/`, `shared/` to rebuild & trigger `cavetto-dev reload`
 */
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const args = process.argv.slice(2);
const target = args.find((a) => a.startsWith("--target="))?.split("=")[1] || "uikit-showcase";
const rebuildWasm = args.includes("--rebuild-wasm");
const noWatch = args.includes("--no-watch");
const tls = args.includes("--tls");
const framework = target.includes("svelte")
  ? "svelte"
  : target.includes("vue")
    ? "vue"
    : target.includes("react")
      ? "react"
      : "solid";
const bundlePath = `dist/${target}.debug.js`;
const readyFile = path.resolve(".cavetto/runtime-ready.json");

function runOrFail(cmd, cmdArgs, extraEnv = {}) {
  const res = spawnSync(cmd, cmdArgs, {
    stdio: "inherit",
    env: { ...process.env, ...extraEnv },
  });
  if (res.status !== 0) {
    throw new Error(`Command failed (${res.status}): ${cmd} ${cmdArgs.join(" ")}`);
  }
}

const hermesDir = process.env.HERMES_LEAN_SYS_DIR || "/home/antigravity/.cache/hermes-vanilla";
const buildEnv = fs.existsSync(hermesDir) ? { HERMES_LEAN_SYS_DIR: hermesDir } : {};

// 1. Ensure gpui_web WASM artifact + Hermes WASM Debug Worker artifact exist
if (rebuildWasm || !fs.existsSync("pkg/cavetto_gpui_web_host_bg.wasm")) {
  console.log("[Cavetto Web Preview] Building cavetto-gpui-web-host WASM...");
  runOrFail("cargo", ["build", "-p", "cavetto-gpui-web-host", "--target", "wasm32-unknown-unknown", "--release"]);
  runOrFail("wasm-bindgen", [
    "--target",
    "web",
    "--out-dir",
    "pkg",
    "target/wasm32-unknown-unknown/release/cavetto_gpui_web_host.wasm",
  ]);
}

const hermesWasmDir = "target/hermes-wasm-debug";
const rebuildHermesWasm = args.includes("--rebuild-hermes-wasm");
if (
  rebuildHermesWasm ||
  !fs.existsSync(path.join(hermesWasmDir, "hermes.wasm")) ||
  !fs.existsSync(path.join(hermesWasmDir, "hermes.js"))
) {
  console.log("[Cavetto Web Preview] Building pinned Hermes WASM debug engine (-DHERMES_ENABLE_DEBUGGER=true)...");
  runOrFail("python3", [
    "tools/bench/build_hermes_wasm.py",
    "--enable-debugger",
    "--out-dir",
    hermesWasmDir,
    "--build-root",
    "target/hermes-wasm-debug-build",
  ]);
}

// 2. Ensure debug JS bundles exist (compiled to debug HBC v99 on serve)
console.log(`[Cavetto Web Preview] Building debug JS bundles (primary: ${target})...`);
runOrFail("node", ["tools/build.mjs", "--all", "--profile=debug"]);

// 3. Ensure `cavetto-web-bridge` & `cavetto-dev` binaries exist
const bridgeBin = fs.existsSync("target/release/cavetto-web-bridge")
  ? "target/release/cavetto-web-bridge"
  : "target/debug/cavetto-web-bridge";
const cliBin = fs.existsSync("target/release/cavetto-dev")
  ? "target/release/cavetto-dev"
  : "target/debug/cavetto-dev";

if (!fs.existsSync(bridgeBin) || !fs.existsSync(cliBin)) {
  console.log("[Cavetto Web Preview] Building cavetto-web-bridge and cavetto-dev...");
  runOrFail("cargo", ["build", "-p", "cavetto-dev-host", "--bin", "cavetto-web-bridge"], buildEnv);
  runOrFail("cargo", ["build", "-p", "cavetto-dev-cli"], buildEnv);
}

fs.mkdirSync(path.dirname(readyFile), { recursive: true });
const bridgeArgs = [
  "--bundle",
  bundlePath,
  "--framework",
  framework,
  "--hermes-wasm-dir",
  hermesWasmDir,
  "--ready-file",
  readyFile,
];
if (tls) bridgeArgs.push("--tls");

console.log(`[Cavetto Web Preview] Starting ${bridgeBin} (${bundlePath})...`);
const bridgeProc = spawn(bridgeBin, bridgeArgs, { stdio: ["ignore", "pipe", "inherit"] });

let readyInfo = null;
bridgeProc.stdout.on("data", (chunk) => {
  const txt = chunk.toString();
  process.stdout.write(txt);
  for (const line of txt.split(/\r?\n/)) {
    if (line.startsWith("CAVETTO_WEB_BRIDGE_READY:")) {
      readyInfo = JSON.parse(line.slice("CAVETTO_WEB_BRIDGE_READY:".length));
      console.log("");
      console.log("=== Cavetto Web Preview Ready ===");
      console.log(`Preview URL  : ${readyInfo.web_url}`);
      console.log(`Engine       : Hermes WASM Worker (HBC v99, Debugger=${readyInfo.hermes_debug_available})`);
      console.log(`RPC Endpoint : ${readyInfo.rpc_endpoint}`);
      console.log(`Ready File   : ${readyFile}`);
      console.log(`CLI Examples :`);
      console.log(`  ${cliBin} wait --ready`);
      console.log(`  ${cliBin} acquire`);
      console.log(`  ${cliBin} observe`);
      console.log(`  ${cliBin} app status`);
      console.log(`  ${cliBin} debug targets`);
      console.log(`  ${cliBin} capture --out results/preview.png`);
      console.log("=================================");
    }
  }
});

let leaseAcquired = false;
let reloadTimer = null;
let rebuilding = false;

function triggerRebuildAndReload(changedFile) {
  if (rebuilding) return;
  rebuilding = true;
  try {
    console.log(`[preview:web] Change detected (${changedFile}); rebuilding JS bundles...`);
    runOrFail("node", ["tools/build.mjs", "--all", "--profile=debug"]);
    if (readyInfo) {
      if (!leaseAcquired) {
        const acq = spawnSync(cliBin, ["acquire"], { encoding: "utf8" });
        leaseAcquired = acq.status === 0;
      }
      let rel = spawnSync(cliBin, ["app", "reload"], { encoding: "utf8" });
      if (rel.status !== 0) {
        const acq = spawnSync(cliBin, ["acquire"], { encoding: "utf8" });
        if (acq.status === 0) {
          leaseAcquired = true;
          rel = spawnSync(cliBin, ["app", "reload"], { encoding: "utf8" });
        }
      }
      if (rel.status === 0) {
        const parsed = JSON.parse(rel.stdout);
        console.log(`[preview:web] Reloaded -> ${parsed?.data?.new_generation || "ok"} (rev ${parsed?.data?.scene_revision})`);
      } else {
        console.warn(`[preview:web] CLI reload skipped/failed: ${rel.stderr || rel.stdout}`);
      }
    }
  } catch (err) {
    console.error(`[preview:web] Rebuild failed: ${err.message}`);
  } finally {
    rebuilding = false;
  }
}

const watchers = [];
if (!noWatch) {
  for (const dir of ["apps", "packages/ui-kit", "renderers", "shared"]) {
    if (!fs.existsSync(dir)) continue;
    const w = fs.watch(dir, { recursive: true }, (_ev, filename) => {
      if (!filename) return;
      clearTimeout(reloadTimer);
      reloadTimer = setTimeout(() => triggerRebuildAndReload(path.join(dir, String(filename))), 150);
    });
    watchers.push(w);
  }
}

function cleanup() {
  for (const w of watchers) w.close();
  if (fs.existsSync(readyFile)) {
    try { fs.unlinkSync(readyFile); } catch {}
  }
  if (!bridgeProc.killed) bridgeProc.kill("SIGTERM");
  process.exit(0);
}

process.on("SIGINT", cleanup);
process.on("SIGTERM", cleanup);
bridgeProc.on("exit", (code) => {
  for (const w of watchers) w.close();
  if (fs.existsSync(readyFile)) {
    try { fs.unlinkSync(readyFile); } catch {}
  }
  process.exit(code ?? 0);
});
