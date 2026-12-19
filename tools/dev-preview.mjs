#!/usr/bin/env node
// @ts-check
/** Build the Web Preview hosts, then supervise one isolated application session. */
import { execFile, spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";
import { parseArgs, promisify } from "node:util";
import { acquire, alive, control, launchProject, projectLock, readInfo, verifyPreviewBinding } from "./project-dev.mjs";

const execute = promisify(execFile);
const debugBuild = ["tools/build.mjs", "--all", "--profile=debug"];
const engine = "spidermonkey-worker";
const suffix = process.platform === "win32" ? ".exe" : "";

/** @param {string[]} args */
export function previewPlan(args) {
  if (args.includes("--hermes") || args.includes("--rebuild-hermes-wasm")) {
    throw Error("Web Preview requires SpiderMonkey WASI. Remove the retired Hermes options.");
  }
  const { values, tokens } = parseArgs({
    args, strict: true, allowPositionals: false, tokens: true,
    options: {
      target: { type: "string" }, project: { type: "string" }, feed: { type: "string" },
      installation: { type: "string" }, "publisher-key": { type: "string" }, port: { type: "string" },
      "rebuild-wasm": { type: "boolean" }, "no-watch": { type: "boolean" },
      tls: { type: "boolean" }, spidermonkey: { type: "boolean" },
    },
  });
  const seen = new Set();
  for (const option of tokens) {
    if (option.kind !== "option") continue;
    if (seen.has(option.name)) throw Error("Duplicate option --" + option.name);
    seen.add(option.name);
  }
  for (const [key, val] of Object.entries(values)) {
    if (typeof val === "string" && !val.trim()) throw Error("Missing value for --" + key);
  }
  const options = {
    tls: !!values.tls, noWatch: !!values["no-watch"], rebuildWasm: !!values["rebuild-wasm"],
    binDir: path.resolve(process.env.CARGO_TARGET_DIR || "target", "debug"),
    wasm: path.resolve(process.env.CARGO_TARGET_DIR || "target", "wasm32-unknown-unknown/release/cavetto_rune_web_host.wasm"),
  };
  if (values.project) {
    if (values.target || values.feed || values.installation || values["publisher-key"] || values.port) {
      throw Error("--project uses its own manifest, sandbox and loopback port");
    }
    const project = fs.realpathSync(values.project);
    if (!fs.existsSync(path.join(project, "cavetto.json"))) throw Error("Missing cavetto.json in " + project);
    return { ...options, project };
  }
  const target = values.target || "shell";
  if (!["shell", "uikit-showcase", "solid", "settings-solid", "settings-redux"].includes(target)) {
    throw Error("Unknown standalone preview target " + target);
  }
  const foundation = target === "shell";
  const installation = values.installation;
  const publisher = values["publisher-key"];
  if ((installation || publisher) && (!foundation || !installation || !publisher)) {
    throw Error("Use --installation=DIR and --publisher-key=FILE together with the Foundation target");
  }
  if (values.feed && !foundation) throw Error("A feed requires the Foundation target");
  const port = values.port ?? (foundation ? "8788" : "0");
  if (!/^\d{1,5}$/.test(port) || Number(port) > 65535) throw Error("Expected a loopback port from 0 to 65535");
  const framework = foundation ? "foundation" : target === "uikit-showcase" ? "uikit" : target === "settings-redux" ? "redux" : "solid";
  const bundle = installation ? "dist/shell.js" : "dist/" + target + ".debug.js";
  const ready = path.resolve(".cavetto/web-runtime-ready.json");
  const bridgeArgs = [
    "--bundle", bundle, "--framework", framework,
    "--listen", "127.0.0.1:0", "--web-listen", "127.0.0.1:" + port, "--ready-file", ready,
    ...(foundation ? ["--feed", values.feed ?? "apps/foundation/welcome.xml"] : []),
    ...(installation && publisher ? ["--installation", installation, "--publisher-key", publisher] : []),
    ...(values.tls ? ["--tls"] : []),
  ];
  return { ...options, noWatch: !!installation || options.noWatch, ready, bridgeArgs, installation };
}

/** @param {string} program @param {string[]} args */
function run(program, args) {
  const result = spawnSync(program, args, { stdio: "inherit" });
  if (result.error) throw result.error;
  if (result.status !== 0) throw Error(program + " failed (" + (result.signal || result.status) + ")");
}

/** @param {ReturnType<typeof previewPlan>} plan */
function prepare(plan) {
  const wasm = "pkg/cavetto_rune_web_host_bg.wasm";
  const binding = "pkg/cavetto_rune_web_host.js";
  const verify = ["tools/verify-web-abi.mjs", "--wasm=" + wasm];
  run("bash", ["tools/build-core-web.sh"]);
  run("cargo", ["build", "--locked", "-p", "cavetto-rune-web-host", "--target", "wasm32-unknown-unknown", "--release"]);
  // The binding is a graph of generated modules and a transformed WASM.
  // Matching timestamps or exports cannot prove all snippets still exist.
  let rebuild = plan.rebuildWasm;
  try {
    verifyPreviewBinding(process.cwd());
    rebuild ||= fs.statSync(plan.wasm).mtimeMs > Math.min(fs.statSync(binding).mtimeMs, fs.statSync(wasm).mtimeMs)
      || spawnSync(process.execPath, verify).status !== 0;
  } catch (error) {
    if (error instanceof Error && "code" in error && error.code === "ENOENT") rebuild = true;
    else throw error;
  }
  if (rebuild) run("wasm-bindgen", ["--target", "web", "--out-dir", "pkg", plan.wasm]);
  run(process.execPath, [...verify, "--stage-fonts"]);
  verifyPreviewBinding(process.cwd());
  run("cargo", ["build", "--locked", "-p", "cavetto-dev-host", "--bin", "cavetto-web-bridge",
    "-p", "cavetto-dev-cli", "--bin", "cavetto-dev"]);
}

/** @param {string} ready @param {string} session @param {number | undefined} pid */
export function removeOwnedReady(ready, session, pid) {
  const current = readInfo(ready);
  if (session && current?.pid === pid && current?.session_id === session) fs.unlinkSync(ready);
}

/** @param {Extract<ReturnType<typeof previewPlan>, {ready: string}>} plan */
async function launchBundled(plan) {
  const unlock = await projectLock(process.cwd(), "web", 0);
  const bridge = path.join(plan.binDir, "cavetto-web-bridge" + suffix);
  const cli = path.join(plan.binDir, "cavetto-dev" + suffix);
  const abort = new AbortController();
  /** @type {import("node:child_process").ChildProcess | undefined} */
  let child;
  /** @type {import("node:fs").FSWatcher[]} */
  const watchers = [];
  /** @type {NodeJS.Timeout | undefined} */
  let timer;
  let session = "";
  let pending = false;
  let rebuilding = false;
  const stop = () => {
    abort.abort();
    if (child && child.exitCode === null && child.signalCode === null) child.kill();
  };
  async function rebuild() {
    if (rebuilding || !session || abort.signal.aborted) return;
    rebuilding = true;
    try {
      while (pending && !abort.signal.aborted) {
        pending = false;
        await execute(process.execPath, debugBuild, { signal: abort.signal });
        if (pending) continue;
        if (readInfo(plan.ready)?.session_id !== session) throw Error("Web Preview session changed");
        await acquire(cli, plan.ready, abort.signal);
        const receipt = await control(cli, plan.ready, ["app", "reload"], abort.signal);
        console.log("[preview:web] Reloaded", receipt?.new_generation || session);
      }
    } catch (error) {
      if (!abort.signal.aborted) console.error("[preview:web]", error instanceof Error ? error.message : "Reload failed");
    } finally {
      rebuilding = false;
      if (pending && !abort.signal.aborted) void rebuild();
    }
  }
  process.on("SIGINT", stop);
  process.on("SIGTERM", stop);
  try {
    const previous = readInfo(plan.ready);
    if (previous && alive(previous.pid)) throw Error("Already running: " + plan.ready);
    if (previous) fs.unlinkSync(plan.ready);
    if (!plan.installation) run(process.execPath, debugBuild);
    const proc = spawn(bridge, plan.bridgeArgs, { stdio: ["ignore", "pipe", "inherit"] });
    child = proc;
    const prefix = "CAVETTO_WEB_BRIDGE_READY:";
    const lines = createInterface({ input: proc.stdout });
    await new Promise((resolve, reject) => {
      const deadline = setTimeout(() => {
        stop();
        reject(Error("Web Preview did not publish its ready file"));
      }, 60_000);
      proc.once("error", error => { clearTimeout(deadline); reject(error); });
      proc.once("close", (code, signal) => {
        clearTimeout(deadline);
        if (abort.signal.aborted || (code === 0 && session)) resolve(undefined);
        else reject(Error("Web Preview exited (" + (signal || code) + ")"));
      });
      lines.on("line", line => {
        if (!line.startsWith(prefix)) return console.log(line);
        try {
          const info = JSON.parse(line.slice(prefix.length));
          const record = readInfo(plan.ready);
          if (info.engine !== engine || !record || record.session_id !== info.session_id || record.pid !== proc.pid) {
            throw Error("Unexpected Web Preview connection");
          }
          session = record.session_id;
          clearTimeout(deadline);
          console.log(line);
          console.log("Web Preview", info.web_url);
          console.log("Ready file", plan.ready);
          for (const command of ["wait --ready --after-frame-seq 0", "acquire", "app status", "debug targets", "mcp-stdio"]) {
            console.log(JSON.stringify(cli), "--ready-file", JSON.stringify(plan.ready), command);
          }
          if (!plan.noWatch) {
            for (const dir of ["apps", "packages/ui-kit", "renderers", "shared"]) {
              if (!fs.existsSync(dir)) continue;
              watchers.push(fs.watch(dir, { recursive: true }, () => {
                pending = true;
                clearTimeout(timer);
                timer = setTimeout(() => void rebuild(), 175);
              }));
            }
          }
        } catch (error) {
          stop();
          reject(error);
        }
      });
    });
  } finally {
    process.off("SIGINT", stop);
    process.off("SIGTERM", stop);
    clearTimeout(timer);
    for (const watcher of watchers) watcher.close();
    stop();
    try {
      removeOwnedReady(plan.ready, session, child?.pid);
    } finally {
      unlock();
    }
  }
}

/** @param {string[]} args */
async function main(args) {
  const plan = previewPlan(args);
  prepare(plan);
  if ("project" in plan) {
    await launchProject({ project: plan.project, web: true, binDir: plan.binDir, webRoot: process.cwd(),
      noWatch: plan.noWatch, tls: plan.tls });
  } else {
    await launchBundled(plan);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2)).catch(error => {
    console.error("[preview:web]", error instanceof Error ? error.message : error);
    process.exitCode = 1;
  });
}
