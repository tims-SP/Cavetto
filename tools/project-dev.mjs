// @ts-check
// Loaded directly from both repository launchers on Node 22 and bundled into cavetto-app.
import { execFile, spawn } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as delay } from "node:timers/promises";
import { promisify } from "node:util";
import { generatedImports, verifyWebABI, verifyWorkerABI } from "./web-abi.mjs";

const execute = promisify(execFile);
const WEB_FILES = [
  "platforms/web/cavetto-foundation.js",
  "platforms/web/cavetto-board-item-intake.js",
  "platforms/web/cavetto-builtin-access.js",
  "platforms/web/cavetto-local-file.js",
  "platforms/web/cavetto-video.js",
  "platforms/web/cavetto-video-static.js",
  "platforms/web/cavetto-video-worker.js",
  "platforms/web/cavetto-spidermonkey-worker.js",
  "platforms/web/cavetto-spidermonkey.js",
  "platforms/web/cavetto-wasi.js",
  "platforms/web/cavetto-web-runtime.html",
  "platforms/web/cavetto-web-runtime.js",
];
const PREVIEW_ASSETS = [
  "cavetto_rune_web_host_bg.wasm",
  "cavetto_spidermonkey.wasm",
  "Inter-Regular.ttf",
  "Inter-Medium.ttf",
  "Inter-SemiBold.ttf",
  "Inter-LICENSE.txt",
];
const VIDEO_ASSETS = ["cavetto_video.wasm", "cavetto_video.LICENSE.txt", "cavetto_video.RELINK.txt"];
const WASM_HEADER = Buffer.from([0, 97, 115, 109, 1, 0, 0, 0]);

/** @param {string} root @param {string} rel */
function webFile(root, rel) {
  let file = root;
  for (const part of ["", ...rel.split("/")]) {
    file = path.join(file, part);
    if (fs.lstatSync(file).isSymbolicLink()) throw new Error("Symbolic link in Web asset " + file);
  }
  const stat = fs.statSync(file);
  if (!stat.isFile() || stat.size === 0) throw new Error("Missing or empty Web asset " + file);
  fs.accessSync(file, fs.constants.R_OK);
  return file;
}

/**
 * Resolve literal imports without executing generated code. Shared with
 * Python staging and architecture checks via verify-web-abi.mjs.
 * @param {string} pkg @param {string} name
 */
export function generatedModules(pkg, name) {
  if (!/^[a-zA-Z0-9_]+$/.test(name)) throw Error("Invalid Web binding name");
  const entry = name + ".js";
  const pending = new Set([entry]);
  let binding = "";
  for (const rel of pending) {
    const file = webFile(pkg, rel);
    const source = fs.readFileSync(file, "utf8");
    if (rel === entry) binding = source;
    for (const spec of generatedImports(source)) {
      const resolved = path.posix.join(path.posix.dirname(rel), spec);
      if (!spec.startsWith("./") || spec.split("/").includes("..") ||
          /[\\:%?#\0]/.test(spec) || !resolved.startsWith("snippets/") || !resolved.endsWith(".js")) {
        throw new Error("Unexpected relative import in Web asset " + file);
      }
      pending.add(resolved);
    }
  }
  pending.delete(entry);
  return { binding, snippets: [...pending] };
}

/**
 * Verify exactly the generated Rune binding and its reachable snippets. The
 * distribution builder follows the same imports in tools/rune_web_assets.py.
 * Never execute a module to discover its dependencies.
 * @param {string} root Directory containing pkg/.
 * @param {{requireVideo?: boolean, runtime?: string}} options A legacy binding can still be
 *   inspected for reuse before the source launcher builds the media module.
 */
export function verifyPreviewBinding(root, { requireVideo = false, runtime } = {}) {
  const pkg = path.resolve(root, "pkg");
  const pending = new Set(PREVIEW_ASSETS);
  const video = requireVideo || VIDEO_ASSETS.some(name =>
    fs.lstatSync(path.join(pkg, name), { throwIfNoEntry: false }));
  if (video) for (const name of VIDEO_ASSETS) pending.add(name);
  for (const rel of pending) {
    const file = webFile(pkg, rel);
    if (rel === "cavetto_spidermonkey.wasm") {
      verifyWorkerABI(fs.readFileSync(file));
    } else if (rel.endsWith(".wasm")) {
      const fd = fs.openSync(file, "r");
      try {
        const header = Buffer.alloc(WASM_HEADER.length);
        if (fs.readSync(fd, header) !== header.length || !header.equals(WASM_HEADER)) {
          throw new Error("Invalid WASM header in " + file);
        }
      } finally {
        fs.closeSync(fd);
      }
    }
    if (rel.endsWith(".txt")) {
      const text = new TextDecoder("utf-8", { fatal: true }).decode(fs.readFileSync(file));
      if (!text.trim()) throw new Error("Empty redistribution notice in " + file);
    }
  }
  const { binding } = generatedModules(pkg, "cavetto_rune_web_host");
  if (video) {
    verifyWebABI(fs.readFileSync(path.join(pkg, "cavetto_rune_web_host_bg.wasm")),
      fs.readFileSync(path.join(pkg, "cavetto_video.wasm")), runtime, binding);
  }
}

/**
 * A SyntaxError can contain parts of the message, such as an echoed request
 * header. Corrupt launch records and CLI replies are not safe to log verbatim.
 * @param {string} text
 * @param {string} label
 */
function parseObject(text, label) {
  let value;
  try {
    value = JSON.parse(text);
  } catch {
    throw new Error("Invalid " + label);
  }
  if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error("Invalid " + label);
  return value;
}

/** @param {string} root */
function runtimeDirectory(root) {
  const dir = path.join(root, ".cavetto");
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  if (!fs.lstatSync(dir).isDirectory()) throw new Error("Expected a real directory at " + dir);
  return dir;
}

/** @param {number} pid */
export function alive(pid) {
  if (!Number.isSafeInteger(pid) || pid < 1) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error instanceof Error && "code" in error && error.code === "EPERM";
  }
}

/**
 * Only writers of the same project/profile share a lock. Other profiles and
 * independent Web/native sessions do not block each other.
 * @param {string} project
 * @param {string} name
 * @param {number} timeout
 * @returns {Promise<() => void>}
 */
export async function projectLock(project, name, timeout) {
  const file = path.join(runtimeDirectory(project), name + ".lock");
  const owner = JSON.stringify({ pid: process.pid, token: randomUUID() });
  const until = Date.now() + timeout;
  while (true) {
    try {
      fs.writeFileSync(file, owner, { flag: "wx", mode: 0o600 });
      return () => {
        if (fs.existsSync(file) && fs.readFileSync(file, "utf8") === owner) fs.unlinkSync(file);
      };
    } catch (error) {
      if (!(error instanceof Error && "code" in error && error.code === "EEXIST")) throw error;
    }
    const info = fs.lstatSync(file, { throwIfNoEntry: false });
    if (!info) continue;
    if (!info.isFile()) throw new Error("Invalid lock file " + file);
    try {
      const data = fs.readFileSync(file, "utf8");
      const pid = data && parseObject(data, "project lock " + file).pid;
      if (data && (!Number.isSafeInteger(pid) || pid < 1)) throw new Error("Invalid project lock " + file);
      if (data && !alive(pid)) {
        fs.unlinkSync(file);
        continue;
      }
    } catch (error) {
      if (error instanceof Error && "code" in error && error.code === "ENOENT") continue;
      throw error;
    }
    if (Date.now() >= until) throw new Error("Project busy (" + name + ")");
    await delay(100);
  }
}

/** @param {string} project @param {string} id */
function nativeDataDir(project, id) {
  const state = process.env.XDG_STATE_HOME || (process.platform === "win32" && process.env.LOCALAPPDATA);
  const base = state && path.isAbsolute(state) ? state : path.join(os.homedir(), ".local/state");
  const hash = createHash("sha256").update(project + "\0" + id).digest("hex");
  return path.join(base, "cavetto-dev", "native", "projects", hash);
}

/** @param {string} file */
export function readInfo(file) {
  const info = fs.lstatSync(file, { throwIfNoEntry: false });
  if (!info) return null;
  if (!info.isFile() || info.size > 65536) throw new Error("Invalid ready file " + file);
  const value = parseObject(fs.readFileSync(file, "utf8"), "ready descriptor " + file);
  if (value?.schema !== "cavetto-runtime-ready/v1" || !Number.isSafeInteger(value.pid) || value.pid < 1
    || typeof value.session_id !== "string" || !value.session_id) throw new Error("Invalid ready descriptor " + file);
  return value;
}

// Bind cleanup once at the first verified ready message. PID and session
// identify the listener, but a successor can publish exactly the same bytes.
/** @param {string} ready @param {string} session @param {number | undefined} pid */
export function retainReady(ready, session, pid) {
  const parent = path.dirname(ready);
  const directory = fs.lstatSync(parent, { bigint: true });
  const original = fs.lstatSync(ready, { bigint: true });
  if (!original.isFile() || original.nlink !== 1n || original.size > 65536n) {
    throw new Error("Invalid ready file " + ready);
  }
  const fd = fs.openSync(ready, fs.constants.O_RDONLY | (fs.constants.O_NONBLOCK ?? 0) | (fs.constants.O_NOFOLLOW ?? 0));
  function sameParent() {
    const dir = fs.lstatSync(parent, { bigint: true, throwIfNoEntry: false });
    return dir?.isDirectory() && dir.dev === directory.dev && dir.ino === directory.ino;
  }
  /** @param {string} file */
  function owns(file) {
    const entry = fs.lstatSync(file, { bigint: true, throwIfNoEntry: false });
    return sameParent() && entry?.isFile() && entry.nlink === 1n && entry.dev === original.dev && entry.ino === original.ino;
  }
  function snapshot() {
    const bytes = Buffer.alloc(Number(original.size) + 1);
    return bytes.subarray(0, fs.readSync(fd, bytes, 0, bytes.length, 0));
  }
  let closed = false;
  function close() {
    if (closed) return;
    closed = true;
    fs.closeSync(fd);
  }
  try {
    const held = fs.fstatSync(fd, { bigint: true });
    if (held.dev !== original.dev || held.ino !== original.ino || !owns(ready)) {
      throw new Error("Ready file changed");
    }
    const bytes = snapshot();
    const record = parseObject(bytes.toString("utf8"), "ready descriptor " + ready);
    if (!session || !pid || record.schema !== "cavetto-runtime-ready/v1" ||
        record.pid !== pid || record.session_id !== session || BigInt(bytes.length) !== original.size) {
      throw new Error("Unexpected ready descriptor");
    }
    return () => {
      if (closed) return;
      try {
        if (!owns(ready) || !snapshot().equals(bytes)) return;
        // A concurrent rename may still win. Check what actually moved,
        // and never overwrite a new publication when restoring a replacement.
        const dir = fs.mkdtempSync(path.join(parent, ".cavetto-retire-"));
        const staged = path.join(dir, "record");
        try {
          if (!owns(ready)) return;
          try {
            fs.renameSync(ready, staged);
          } catch (error) {
            if (error instanceof Error && "code" in error && error.code === "ENOENT") return;
            throw error;
          }
          if (!owns(staged) || !snapshot().equals(bytes)) {
            if (!sameParent() || !fs.lstatSync(staged).isFile()) throw new Error("Ready file changed");
            fs.linkSync(staged, ready);
          }
          close();
          fs.unlinkSync(staged);
        } finally {
          // Never recursively remove an entry that could not be restored.
          if (!fs.lstatSync(staged, { throwIfNoEntry: false })) fs.rmdirSync(dir);
        }
      } finally {
        close();
      }
    };
  } catch (error) {
    close();
    throw error;
  }
}

/** @param {string} project @param {AbortSignal} signal */
async function buildProject(project, signal) {
  // Invoke npm without shell interpolation, including on Windows.
  const npmCli = process.env.npm_execpath || (process.platform === "win32"
    ? path.join(path.dirname(process.execPath), "node_modules/npm/bin/npm-cli.js") : "");
  const args = ["run", "build", "--", "--profile=debug"];
  if (npmCli) args.unshift(npmCli);
  const env = { ...process.env };
  for (const prefix of ["", "SIMCTL_CHILD_"]) {
    for (const key of ["RUNTIME_TOKEN", "RUNTIME_ENDPOINT", "OBSERVER_TOKEN"]) {
      delete env[prefix + "CAVETTO_DEV_" + key];
    }
  }
  const child = spawn(npmCli ? process.execPath : "npm", args, { cwd: project, env, signal, stdio: "inherit" });
  await new Promise((resolve, reject) => {
    child.once("error", reject);
    child.once("close", status => status === 0 ? resolve(undefined) : reject(new Error("Debug build failed")));
  });
  const manifest = parseObject(fs.readFileSync(path.join(project, "dist/app.debug.js.manifest.json"), "utf8"),
    "SDK debug manifest");
  if (typeof manifest.artifact_id !== "string" || manifest.build_profile !== "debug"
    || manifest.framework !== "solid") throw new Error("Expected an SDK debug manifest");
  return manifest.artifact_id;
}

/**
 * @param {string} cli
 * @param {string} ready
 * @param {string[]} args
 * @param {AbortSignal} signal
 */
export async function control(cli, ready, args, signal) {
  // The user token is inherited through the environment. Do not dump the child
  // process, response body, endpoint credentials or the user's full environment.
  const { stdout } = await execute(cli, ["--ready-file", ready, ...args], {
    signal, timeout: 45_000, encoding: "utf8",
  }).catch(error => {
    const failure = "cavetto-dev " + args[0] + " failed";
    if (typeof error.stdout === "string" && error.stdout) {
      const response = parseObject(error.stdout, "cavetto-dev response");
      if (response.error?.code === "LEASE_CONFLICT") {
        throw new Error(failure + ". Another controller holds the lease. Save again after it expires.");
      }
    }
    throw new Error(failure);
  });
  const response = parseObject(stdout, "cavetto-dev response");
  if (response.ok !== true) throw new Error("cavetto-dev " + args[0] + " was rejected");
  return response.data;
}

/** @param {string} cli @param {string} ready @param {AbortSignal} signal */
export async function acquire(cli, ready, signal) {
  // Web's local inspector can briefly hold the controller. Do not displace
  // another developer, or spin on failed commands.
  const session = (await control(cli, ready, ["status"], signal))?.session;
  const remaining = Date.parse(session?.lease_expires_at) - Date.now();
  if (session?.controller_principal?.startsWith("web-hud-") && remaining > 0 && remaining <= 5000) {
    await delay(remaining + 25, undefined, { signal });
  }
  await control(cli, ready, ["acquire", "--ttl-secs", "5"], signal);
}

/**
 * Start one foreground development target. Source edits queue behind the current
 * build. A failed build never sends a reload to the active host.
 * @param {{
 *   project: string, binDir: string, web?: boolean, webRoot?: string,
 *   noWatch?: boolean, tls?: boolean,
 * }} options
 * @returns {Promise<void>}
 */
export async function launchProject(options) {
  const { project, binDir, web = false, webRoot = ".", noWatch = false, tls = false } = options;
  const root = fs.realpathSync(project);
  const target = web ? "web" : "native";
  const suffix = process.platform === "win32" ? ".exe" : "";
  const host = path.resolve(binDir, (web ? "cavetto-web-bridge" : "cavetto-dev-host") + suffix);
  const cli = path.resolve(binDir, "cavetto-dev" + suffix);
  for (const binary of [host, cli]) fs.accessSync(binary, fs.constants.X_OK);
  if (web) {
    for (const file of WEB_FILES) webFile(path.resolve(webRoot), file);
    const runtime = fs.readFileSync(path.join(webRoot, "platforms/web/cavetto-web-runtime.js"), "utf8");
    verifyPreviewBinding(webRoot, { requireVideo: true, runtime });
  }

  const ready = path.join(runtimeDirectory(root), target + "-runtime-ready.json");
  const bundle = path.join(root, "dist/app.debug.js");
  const unlock = await projectLock(root, target, 0);
  const abort = new AbortController();
  /** @type {import("node:fs").FSWatcher[]} */
  const watchers = [];
  /** @type {import("node:child_process").ChildProcess | undefined} */
  let child;
  /** @type {NodeJS.Timeout | undefined} */
  let timer;
  /** @type {NodeJS.Timeout | undefined} */
  let readyTimer;
  /** @type {string | undefined} */
  let session;
  /** @type {(() => void) | undefined} */
  let retireReady;
  let pending = false;
  let running = false;
  const stop = () => {
    abort.abort();
    if (child && child.exitCode === null && child.signalCode === null) {
      if (child.stdin?.writable) child.stdin.end();
      child.kill();
    }
  };
  process.on("SIGINT", stop);
  process.on("SIGTERM", stop);
  try {
    const previous = readInfo(ready);
    if (previous && alive(previous.pid)) throw new Error("Already running: " + ready);
    if (previous) fs.unlinkSync(ready);
    if (!noWatch) {
      const change = () => {
        pending = true;
        clearTimeout(timer);
        timer = setTimeout(() => void reload(), 175);
      };
      watchers.push(fs.watch(path.join(root, "src"), { recursive: true }, change));
      watchers.push(fs.watch(root, (_, file) => {
        if (!file || file === "cavetto.json" || file === "tsconfig.json") change();
      }));
    }
    const identity = await buildProject(root, abort.signal);
    const args = [
      "--framework", "solid", "--listen", "127.0.0.1:0", "--ready-file", ready,
      ...(web
        ? ["--project", root, "--web-root", path.resolve(webRoot), "--web-listen", "127.0.0.1:0"]
        : ["--bundle", bundle, "--profile", "debug", "--data-dir", nativeDataDir(root, identity)]),
      ...(tls ? ["--tls"] : []),
    ];

    // Only SDK hosts advertising watch_feedback receive terminal save results.
    // Keep diagnostics and paths in the developer's terminal.
    const watchProject = !noWatch;
    let feedback = false;
    /** @param {"B" | "R" | "S"} outcome */
    function reportSave(outcome) {
      if (feedback && proc.stdin?.writable) proc.stdin.write(outcome);
    }

    async function reload() {
      if (running || !pending || !session || abort.signal.aborted) return;
      running = true;
      let built = false;
      try {
        while (pending && !abort.signal.aborted) {
          pending = false;
          built = false;
          let nextId;
          try {
            nextId = JSON.parse(fs.readFileSync(path.join(root, "cavetto.json"), "utf8"))?.id;
          } catch {
            throw new Error("Cannot read cavetto.json. Check the file and save again.");
          }
          if (nextId !== identity) throw new Error("Application id changed. Restart development to switch storage.");
          const next = await buildProject(root, abort.signal);
          if (pending) continue;
          if (identity !== next) throw new Error("Application id changed. Restart development to switch storage.");
          built = true;
          if (readInfo(ready)?.session_id !== session) throw new Error("Development target changed");
          await acquire(cli, ready, abort.signal);
          await control(cli, ready, ["app", "reload"], abort.signal);
          reportSave("S");
          console.log("Reloaded " + target + " application");
        }
      } catch (error) {
        if (!abort.signal.aborted) {
          reportSave(built ? "R" : "B");
          console.error(error instanceof Error ? error.message : "Reload failed");
        }
      } finally {
        running = false;
        if (pending && !abort.signal.aborted) void reload();
      }
    }

    if (abort.signal.aborted) return;
    console.log("Starting", host, ...args);
    const env = { ...process.env, CAVETTO_PREVIEW_WATCH: watchProject ? "1" : undefined };
    const proc = watchProject
      ? spawn(host, args, { cwd: root, env, stdio: ["pipe", "pipe", "inherit"] })
      : spawn(host, args, { cwd: root, env, stdio: ["ignore", "pipe", "inherit"] });
    proc.stdin?.on("error", () => {
      feedback = false;
      if (!abort.signal.aborted) console.error("Project build status unavailable. Check this terminal.");
    });
    child = proc;
    const lines = createInterface({ input: proc.stdout });
    const prefix = web ? "CAVETTO_WEB_BRIDGE_READY:" : "CAVETTO_DEV_HOST_READY:";
    await new Promise((resolve, reject) => {
      readyTimer = setTimeout(() => {
        stop();
        reject(new Error("Host did not publish its ready descriptor within 60 seconds"));
      }, 60_000);
      lines.on("line", line => {
        if (!line.startsWith(prefix)) {
          console.log(line);
          return;
        }
        try {
          const info = parseObject(line.slice(prefix.length), "host ready message");
          const record = readInfo(ready);
          if (!record || record.pid !== proc.pid || record.session_id !== info.session_id
            || (web && info.engine !== "spidermonkey-worker")) throw new Error("Unexpected development target");
          retireReady ??= retainReady(ready, record.session_id, proc.pid);
          session = record.session_id;
          feedback = watchProject && info.watch_feedback === true;
          clearTimeout(readyTimer);
          console.log(line);
          if (web) console.log("Web Preview", info.web_url);
          console.log("Ready file", ready);
          console.log(JSON.stringify(cli), "--ready-file", JSON.stringify(ready), "app status");
          void reload();
        } catch (error) {
          stop();
          reject(error);
        }
      });
      proc.once("error", reject);
      proc.once("close", (status, signal) => {
        if (abort.signal.aborted || (status === 0 && session)) resolve(undefined);
        else reject(new Error("Host exited (" + (signal || status) + ")"));
      });
    });
  } catch (error) {
    if (!(error instanceof Error && error.name === "AbortError")) throw error;
  } finally {
    clearTimeout(readyTimer);
    clearTimeout(timer);
    for (const watcher of watchers) watcher.close();
    process.off("SIGINT", stop);
    process.off("SIGTERM", stop);
    stop();
    try {
      retireReady?.();
    } finally {
      unlock();
    }
  }
}
