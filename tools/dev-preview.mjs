#!/usr/bin/env node
// @ts-check
/** Build the Web Preview hosts, then supervise one isolated application session. */
import { nodeOptions } from "./node-options.mjs";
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
  const { options: nodeFlags } = nodeOptions(args);
  args = args.filter(arg => !nodeFlags.includes(arg));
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
    nodeFlags,
    tls: !!values.tls, noWatch: !!values["no-watch"], rebuildWasm: !!values["rebuild-wasm"],
    binDir: path.resolve(process.env.CARGO_TARGET_DIR || "target", "debug"),
    wasm: path.resolve(process.env.CARGO_TARGET_DIR || "target", "wasm32-unknown-unknown/release/cavetto_rune_web_host.wasm"),
  };
  if (values.project) {
    if (nodeFlags.length) throw Error("Node flags require a bundled application");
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
  if (installation && nodeFlags.length) throw Error("Signed Foundation packages do not support Node");
  const publisher = values["publisher-key"];
  if ((installation || publisher) && (!foundation || !installation || !publisher)) {
    throw Error("Use --installation=DIR and --publisher-key=FILE together with the Foundation target");
  }
  if (values.feed !== undefined && (!values.feed || !foundation)) {
    throw Error("Use a local feed path with the Foundation target");
  }
  const port = values.port ?? (foundation ? "8788" : "0");
  if (!/^\d{1,5}$/.test(port) || Number(port) > 65535) throw Error("Expected a loopback port from 0 to 65535");
  const framework = foundation ? "foundation" : target === "uikit-showcase" ? "uikit" : target === "settings-redux" ? "redux" : "solid";
  const bundle = installation ? "dist/shell.js" : "dist/" + target + ".debug.js";
  const ready = path.resolve(".cavetto/web-runtime-ready.json");
  const bridgeArgs = [
    ...nodeFlags,
    "--bundle", bundle, "--framework", framework,
    "--listen", "127.0.0.1:0", "--web-listen", "127.0.0.1:" + port, "--ready-file", ready,
    ...(values.feed ? ["--feed", path.resolve(values.feed)] : []),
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

// Publish the Worker, the generated binding, its imported snippets and the
// pinned fonts together. Build and verify outside pkg/ so another active
// preview can keep reading the previous generation on any tool failure.
const webAssets = "tools/rune_web_assets.py";
const python = process.platform === "win32" ? "python" : "python3";
const host = "cavetto_rune_web_host";
const worker = "cavetto_spidermonkey.wasm";

/** @param {ReturnType<typeof previewPlan>} plan */
function canReuseBinding(plan) {
  if (plan.rebuildWasm) return false;
  const wasm = "pkg/" + host + "_bg.wasm";
  const binding = "pkg/" + host + ".js";
  try {
    verifyPreviewBinding(process.cwd());
    const oldest = Math.min(fs.statSync(binding).mtimeMs, fs.statSync(wasm).mtimeMs);
    return fs.statSync(plan.wasm).mtimeMs <= oldest
      && spawnSync(process.execPath, ["--check", binding]).status === 0
      && spawnSync(process.execPath, ["tools/verify-web-abi.mjs", "--wasm=" + wasm]).status === 0;
  } catch (error) {
    // Missing or corrupt generated files are repairable. Link checks and
    // I/O permissions are mandatory even for an explicit --rebuild-wasm.
    if (error instanceof Error && "code" in error && error.code !== "ENOENT") throw error;
    return false;
  }
}

/** @param {ReturnType<typeof previewPlan>} plan @param {string} staging */
export function stagePreviewBinding(plan, staging) {
  if (!fs.lstatSync(staging).isDirectory()) throw Error("Expected a private Web build directory");
  const pkg = path.join(staging, "pkg");
  fs.mkdirSync(pkg);
  const wasi = path.resolve(process.env.CARGO_TARGET_DIR || "crates/cavetto-spidermonkey/target",
    "wasm32-wasip1/debug/examples/web.wasm");
  if (!fs.lstatSync(wasi).isFile() || !fs.lstatSync(plan.wasm).isFile()) {
    throw Error("Expected regular Cargo Web artifacts");
  }
  fs.copyFileSync(wasi, path.join(pkg, worker), fs.constants.COPYFILE_FICLONE);
  if (canReuseBinding(plan)) {
    for (const name of [host + ".js", host + "_bg.wasm", host + ".d.ts", host + "_bg.wasm.d.ts", "snippets"]) {
      const source = path.join("pkg", name);
      if (fs.existsSync(source)) fs.cpSync(source, path.join(pkg, name), {
        recursive: true, preserveTimestamps: true, mode: fs.constants.COPYFILE_FICLONE,
      });
    }
  } else {
    run("wasm-bindgen", ["--target", "web", "--out-dir", pkg, plan.wasm]);
  }
  run(process.execPath, ["tools/verify-web-abi.mjs", "--stage-fonts-only=" + pkg]);
  const video = path.join(pkg, "cavetto_video.wasm");
  run(python, ["tools/build_media.py", "wasm", "--out", video]);
  verifyPreviewBinding(staging, {requireVideo:true});
  if (!WebAssembly.validate(fs.readFileSync(path.join(pkg, worker)))) throw Error("Invalid WASI Worker");
  run(process.execPath, ["--check", path.join(pkg, host + ".js")]);
  run(process.execPath, ["tools/verify-web-abi.mjs", "--wasm=" + path.join(pkg, host + "_bg.wasm"), "--video=" + video]);
}

/** @param {ReturnType<typeof previewPlan>} plan */
export async function preparePreview(plan) {
  const state = path.resolve(".cavetto");
  const unlock = await projectLock(process.cwd(), "web-build", 0);
  let staging;
  try {
    run(python, [webAssets, "--recover"]);
    run("bash", ["tools/build-core-web.sh", "web", "--compile-only"]);
    run("cargo", ["build", "--locked", "-p", "cavetto-rune-web-host", "--target", "wasm32-unknown-unknown", "--release"]);
    run("cargo", ["build", "--locked", "-p", "cavetto-dev-host", "--bin", "cavetto-web-bridge",
      "-p", "cavetto-dev-cli", "--bin", "cavetto-dev"]);

    staging = fs.mkdtempSync(path.join(state, "web-build-"));
    stagePreviewBinding(plan, staging);
    run(python, [webAssets, "--publish", staging]);
  } finally {
    try {
      if (staging) fs.rmSync(staging, { recursive: true, force: true });
    } finally {
      unlock();
    }
  }
}

/** @param {string} ready @param {string} session @param {number | undefined} pid */
export function removeOwnedReady(ready, session, pid) {
  const current = readInfo(ready);
  if (session && current?.pid === pid && current?.session_id === session) fs.unlinkSync(ready);
}

// One edited module can be matched against the last build. Renames, missing
// filenames and batches spanning files may change resolution across bundles.
/** @param {string | null} previous @param {string} event @param {string} directory @param {string | null} file */
export function previewChange(previous, event, directory, file) {
  if (event !== "change" || !file || !/\.[cm]?[jt]sx?$/.test(file)) return "";
  const moduleId = directory + "/" + file.replaceAll(path.sep, "/");
  return previous === null || previous === moduleId ? moduleId : "";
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
  /** @type {string | null} */
  let pending = null;
  let retryAll = false;
  let rebuilding = false;
  const stop = () => {
    abort.abort();
    if (child && child.exitCode === null && child.signalCode === null) child.kill();
  };
  async function rebuild() {
    if (rebuilding || !session || abort.signal.aborted) return;
    rebuilding = true;
    try {
      while (pending !== null && !abort.signal.aborted) {
        const args = [...debugBuild, ...plan.nodeFlags];
        if (pending && !retryAll && !plan.nodeFlags.length) args.push("--changed=" + pending);
        pending = null;
        // A failed build can leave unpublished changes in more than one app.
        retryAll = true;
        await execute(process.execPath, args, { signal: abort.signal });
        retryAll = false;
        if (pending !== null) continue;
        if (readInfo(plan.ready)?.session_id !== session) throw Error("Web Preview session changed");
        await acquire(cli, plan.ready, abort.signal);
        const receipt = await control(cli, plan.ready, ["app", "reload"], abort.signal);
        console.log("[preview:web] Reloaded", receipt?.new_generation || session);
      }
    } catch (error) {
      if (!abort.signal.aborted) console.error("[preview:web]", error instanceof Error ? error.message : "Reload failed");
    } finally {
      rebuilding = false;
      if (pending !== null && !abort.signal.aborted) void rebuild();
    }
  }
  process.on("SIGINT", stop);
  process.on("SIGTERM", stop);
  try {
    const previous = readInfo(plan.ready);
    if (previous && alive(previous.pid)) throw Error("Already running: " + plan.ready);
    if (previous) fs.unlinkSync(plan.ready);
    if (!plan.installation) run(process.execPath, [...debugBuild, ...plan.nodeFlags]);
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
              watchers.push(fs.watch(dir, { recursive: true }, (event, file) => {
                pending = previewChange(pending, event, dir, file);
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
  if (plan.nodeFlags.length) process.env.CAVETTO_NODE_WEB = "1";
  await preparePreview(plan);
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
