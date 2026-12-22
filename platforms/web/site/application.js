// Spec: docs/specs/runtime-and-core.md. Native ES modules with generated
// wasm-bindgen declarations. The page only wires Host events and resources.
import releases from "./apps/releases.js";
import init, {
  CavettoCaptions, cavetto_web_commit_batch, cavetto_web_snapshot,
  cavetto_web_start, cavetto_web_validate_batches, parse_local_feed,
} from "./pkg/cavetto_rune_web_host.js";
import * as hostBindings from "./pkg/cavetto_rune_web_host.js";
import { prepareEngine, SpiderMonkeyWorker } from "./cavetto-spidermonkey.js";
import { filesWebDAV } from "./files-webdav.js";
import { packageReview } from "./package-review.js";
import { fileGesture, trackFileGestures } from "./cavetto-local-file.js";

/** @param {string} path @param {AbortSignal} signal */
async function asset(path, signal) {
  const response = await fetch(path, {signal, mode:"same-origin", redirect:"error", credentials:"omit"});
  if (!response.ok) throw new Error("Missing installed resource");
  return response;
}

/** @param {string} name @param {AbortSignal} signal */
async function bundle(name, signal) {
  if (typeof name !== "string" || !Object.hasOwn(releases, name)) throw new Error("Unknown application");
  const response = await fetch("/apps/" + name + ".json", {
    signal, integrity:releases[name], mode:"same-origin", redirect:"error", credentials:"omit",
  });
  if (!response.ok) throw new Error("Missing built-in release");
  const {manifest, source} = await response.json();
  if (typeof manifest !== "string" || typeof source !== "string" ||
      JSON.parse(manifest).artifact_id !== name.slice(0, -3) + ":release") {
    throw new Error("Invalid application package");
  }
  // WASI verifies the source digest against the manifest before execution.
  return {manifest, source, builtinIntegrity:releases[name]};
}

// Reuse the compiled Host module, never its memory or live Rune state.
/** @type {WebAssembly.Module} */
let hostModule;

/** @param {{text?:string,mode?:string,catalog?:unknown,name?:string}} data @param {AbortSignal} signal */
async function parseReader(data, signal) {
  const parser = new Worker("./reader.js", {type:"module"});
  try {
    return await new Promise((resolve, reject) => {
      signal.throwIfAborted();
      signal.addEventListener("abort", () => reject(signal.reason), {once:true});
      parser.onmessage = ({data}) => {
        if (data && typeof data === "object") resolve(data);
        else reject(Object.assign(new Error("Invalid local feed"), {code:"INVALID_FILE"}));
      };
      parser.onerror = () => reject(Object.assign(new Error("Reader unavailable"), {code:"READER_UNAVAILABLE"}));
      parser.postMessage({module:hostModule, ...data});
    });
  } finally {
    parser.terminate();
  }
}

// Private to the production host. Transfer only the review copies, never
// an installation handle or a VM command. Terminate even a stalled verifier.
/** @param {Uint8Array} bytes @param {Uint8Array} key */
async function cavetto_web_verify_app(bytes, key) {
  if (!(bytes instanceof Uint8Array) || !(key instanceof Uint8Array) || key.byteLength !== 32 ||
      bytes.byteLength <= 64 || bytes.byteLength > (32 << 20) + 64) throw Error("Invalid release input");
  const worker = new Worker("./verify-app.js", {type:"module"});
  const failed = () => Error("Could not verify the selected application");
  let timer;
  try {
    return await new Promise((resolve, reject) => {
      timer = setTimeout(() => reject(failed()), 15000);
      worker.onerror = worker.onmessageerror = () => reject(failed());
      worker.onmessage = ({data}) => data ? resolve(data) : reject(failed());
      worker.postMessage({bytes, key}, [bytes.buffer, key.buffer]);
    });
  } finally {
    clearTimeout(timer);
    worker.terminate();
  }
}

const resources = {
  boardArticleEdit:true,
  canSelectFeed:true,
  filesWebDAV,
  packageReview:(store, digest, open) => packageReview(store, digest, {
    verify:cavetto_web_verify_app, open, hostModule,
  }),
  bundle,
  parseFeed:(text,signal) => parseReader({text},signal),
  get canSelectOpml() {
    if (!(hostModule instanceof WebAssembly.Module)) return false;
    const exports=new Set(WebAssembly.Module.exports(hostModule).map(entry=>entry.name));
    return typeof hostBindings.preview_local_opml === "function" && typeof hostBindings.export_local_opml === "function"
      && exports.has("preview_local_opml") && exports.has("export_local_opml");
  },
  previewOpml:(text,catalog,signal) => parseReader({mode:"preview-opml",text,catalog},signal),
  exportOpml:(catalog,name,signal) => parseReader({mode:"export-opml",catalog,name},signal),
  /** @param {AbortSignal} signal */
  async open(signal) {
    const [shell, xml] = await Promise.all([
      bundle("shell.js", signal),
      asset("/welcome.xml", signal).then(response => response.text()),
    ]);
    const feed = await parseReader({text:xml}, signal);
    return {...shell, feed, feedSource:"welcome", opmlAvailable:resources.canSelectOpml, hasDeck:true, videoEngine:"static"};
  },
};

/**
 * The only application input is Rune's live, revision-bound DOM event.
 * @param {(message:string) => void} warn
 * @param {(message:string) => void} fail
 */
export async function launch(warn, fail) {
  const host = WebAssembly.compileStreaming(asset("/pkg/cavetto_rune_web_host_bg.wasm",
    AbortSignal.timeout(60000)));
  [hostModule] = await Promise.all([host, prepareEngine()]);
  await init({module_or_path:hostModule});
  if (typeof parse_local_feed !== "function") throw new Error("Static Web Host required");
  if (navigator.platform.startsWith("Linux") && navigator.vendor === "Apple Computer, Inc.") {
    globalThis.RUNE_CPU_GL ??= false;
  }
  const frame = () => JSON.parse(cavetto_web_snapshot(false));
  const canvas = () => document.querySelector("canvas[data-rune-canvas]");
  trackFileGestures();
  return new Promise((resolve, reject) => {
    let painted = 0;
    let ready = 0;
    let running = false;
    let stopped = false;
    const timeout = setTimeout(() => stop(), 45000);
    function stop() {
      if (stopped) return;
      stopped = true;
      clearTimeout(timeout);
      if (running) fail("Cavetto stopped. Reopen the workspace to recover your saved changes.");
      else reject(new Error("The workspace could not start"));
      running = false;
    }
    function checkFrame() {
      if (!stopped && !running && ready > 0 && painted >= ready) {
        running = true;
        clearTimeout(timeout);
        resolve();
      }
    }
    window.addEventListener("runepanic", stop);
    window.__cavettoWebHostOnFrame = (_seq, revision, visible) => {
      if (visible) painted = Number(revision);
      queueMicrotask(() => {
        runtime.mediaFrame();
        checkFrame();
      });
    };
    const pending = new Map();
    let sequence = 0;
    window.__cavettoWebHostOnEvents = (json, input) => {
      if (!running) {
        input.free();
        return;
      }
      const gesture = fileGesture(JSON.parse(json));
      const id = ++sequence;
      pending.set(id, input);
      runtime.postMessage({
        type:"dispatch_events", id, gesture, expiresAt:performance.now() + 10000,
        resolveInput:() => JSON.parse(input.resolve()),
      });
    };
    cavetto_web_start(innerWidth, innerHeight, 1n);
    const runtime = new SpiderMonkeyWorker(
      (batches, reset) => cavetto_web_validate_batches(JSON.stringify(batches), reset),
      {
        supported:Array.isArray(frame().mediaSlots),
        captions:CavettoCaptions,
        frame:() => ({snapshot:frame(), canvas:canvas()?.getBoundingClientRect()}),
        report({phase}) {
          if (navigator.mediaSession) {
            navigator.mediaSession.playbackState = phase === "playing" ? "playing" :
              phase === "paused" ? "paused" : "none";
          }
        },
      },
      resources,
    );
    runtime.onerror = stop;
    runtime.onmessage = ({data}) => {
      if (data.type === "emit") {
        cavetto_web_commit_batch(JSON.stringify(data.batchJson));
      } else if (data.type === "ready") {
        if (data.proof.instances !== 8 || !data.proof.revision) return stop();
        ready = data.proof.revision;
        checkFrame();
      } else if (data.type === "cmd_result") {
        pending.get(data.id)?.free();
        pending.delete(data.id);
        if (!data.ok && !data.providerStopped) warn("The action could not finish. Check the current view before trying again.");
      }
      if (data.type === "provider_stopped" || data.providerStopped) {
        warn("An app stopped. You can keep using other apps. Reload the page to restart it.");
      }
    };
    runtime.postMessage({type:"init"});
  });
}
