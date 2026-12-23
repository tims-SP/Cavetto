// Spec: docs/specs/runtime-and-core.md. Native ES modules with generated
// wasm-bindgen declarations. The page only wires Host events and resources.
import releases from "./apps/releases.js";
import init, {
  CavettoCaptions, cavetto_web_commit_batch, cavetto_web_snapshot,
  cavetto_web_start, cavetto_web_validate_batches, parse_local_feed,
} from "./pkg/cavetto_rune_web_host.js";
import * as hostBindings from "./pkg/cavetto_rune_web_host.js";
import { createImageShareAdapter } from "./cavetto-image-sharing.js";
import { prepareEngine, SpiderMonkeyWorker } from "./cavetto-spidermonkey.js";
import { filesWebDAV } from "./files-webdav.js";
import { packageReview } from "./package-review.js";
import { chooseLocalFile, fileGesture, readLocalFeed, trackFileGestures } from "./cavetto-local-file.js";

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

const LOCAL_DOCUMENT_LIMIT = 32 << 20;

const homeReadError = (code, message) => Object.assign(new Error(message), {code});

function confirmLocalFileAction(heading, name, action, signal, dismissed = false) {
  return new Promise((resolve, reject) => {
    const dialog = document.createElement("dialog");
    const title = document.createElement("h2");
    const file = document.createElement("p");
    const actions = document.createElement("footer");
    const deny = document.createElement("button");
    const allow = document.createElement("button");
    const events = new AbortController();
    const on = (node, type, callback) => node.addEventListener(type, callback, {signal:events.signal});
    title.textContent = heading;
    title.id = "home-read-title";
    dialog.setAttribute("aria-labelledby", title.id);
    file.textContent = name;
    file.style.overflowWrap = "anywhere";
    deny.textContent = "Don’t allow";
    deny.autofocus = true;
    allow.textContent = action;
    actions.append(deny, allow);
    dialog.append(title, file, actions);
    function finish(allowed, error) {
      events.abort();
      if (dialog.open) dialog.close();
      dialog.remove();
      if (error) reject(error);
      else resolve(allowed);
    }
    on(signal, "abort", () => finish(false, signal.reason));
    if (signal.aborted) return finish(false, signal.reason);
    on(dialog, "keydown", event => event.stopPropagation());
    on(dialog, "cancel", event => {
      event.preventDefault();
      finish(dismissed);
    });
    on(dialog, "close", () => finish(dismissed));
    on(deny, "click", () => finish(false));
    on(allow, "click", event => {
      if (event.isTrusted && event.button === 0 && dialog.open) finish(true);
    });
    document.body.append(dialog);
    try { dialog.showModal(); }
    catch { finish(false, homeReadError("UNSUPPORTED_CAPABILITY", "File confirmation is unavailable")); }
  });
}

/**
 * The trusted launcher supplies either selected files or the browser picker
 * as the source of registrations. A version changes with each replacement.
 * @typedef {Readonly<{version:1, selection:"local-file"}> |
 * Readonly<{version:1, sources:ReadonlyArray<Readonly<{
 *   sourceId:string, version:string, file:File
 * }>>}>} LocalReaderSources
 */

/** @param {LocalReaderSources | undefined} declaration @param {AbortSignal} lifetime */
function localReaderReview(declaration, lifetime) {
  if (declaration?.version !== 1 ||
      !globalThis.isSecureContext || self !== top || typeof File !== "function" ||
      typeof Worker !== "function" || !(hostModule instanceof WebAssembly.Module) ||
      !WebAssembly.Module.exports(hostModule).some(entry => entry.kind === "function" && entry.name === "parse_local_feed") ||
      typeof globalThis.HTMLDialogElement?.prototype.showModal !== "function") return;
  const fromPicker = "selection" in declaration;
  const entries = fromPicker ? [] : declaration.sources;
  const limit = 32;
  if (fromPicker ? declaration.selection !== "local-file" :
      !Array.isArray(entries) || !entries.length || entries.length > limit) return;
  const files = new Map();
  const sources = [];
  const sourceKey = /^[A-Za-z0-9_-]{1,128}$/;
  /** @param {unknown} file */
  const validFile = file => file instanceof File && file.size > 0 && file.size <= (2 << 20) &&
    file.name.length <= 255 && /^[^/\\\x00-\x1f]+\.(rss|atom|xml)$/i.test(file.name);
  /** @param {string} sourceId @param {string} version @param {File} file */
  function pin(sourceId, version, file) {
    const source = Object.freeze({sourceId, title:file.name, url:`local-feed:${sourceId}/${version}`});
    files.set(sourceId, {source, file});
    return source;
  }
  for (const entry of entries) {
    const {sourceId, version, file} = entry ?? {};
    if (typeof sourceId !== "string" || typeof version !== "string" ||
        !sourceKey.test(sourceId) || !sourceKey.test(version) || files.has(sourceId) ||
        !validFile(file)) return;
    sources.push(pin(sourceId, version, file));
  }
  /** @param {(() => boolean) | undefined} gesture */
  function choose(gesture) {
    const choice = chooseLocalFile(gesture);
    const selection = new AbortController();
    const scope = AbortSignal.any([selection.signal, lifetime]);
    const cancel = () => {
      selection.abort();
      choice.cancel();
    };
    window.addEventListener("pagehide", cancel, {once:true, signal:scope});
    return {cancel, result:choice.result.then(({file, code}) => {
      if (!file) {
        selection.abort();
        return {code};
      }
      // Only the trusted picker can issue this one-use registration. It can
      // inspect metadata; permission to read still comes from confirm().
      return {register() {
        const current = !scope.aborted && document.visibilityState === "visible";
        selection.abort();
        if (!current) return {code:"CANCELLED"};
        if (!validFile(file)) return {code:"INVALID_FILE"};
        if (files.size >= limit) return {code:"REGISTRY_FULL"};
        return {source:pin(crypto.randomUUID(), "1", file)};
      }};
    })};
  }
  return Object.freeze({
    sources:Object.freeze(sources),
    ...(fromPicker && {choose}),
    /** @param {{source:{sourceId:string}, signal:AbortSignal, current:() => boolean}} request */
    async confirm({source, signal, current}) {
      const selected = files.get(source.sourceId);
      const page = new AbortController();
      const scoped = AbortSignal.any([signal, lifetime, page.signal]);
      const isCurrent = () => !scoped.aborted && current() && document.visibilityState === "visible";
      if (selected?.source !== source || !isCurrent()) return {status:"cancelled"};
      document.addEventListener("visibilitychange", () => {
        if (document.visibilityState !== "visible") page.abort();
      }, {signal:scoped});
      window.addEventListener("pagehide", () => page.abort(), {signal:scoped});
      try {
        const label = `${selected.file.name} · ${selected.source.url}`;
        const allowed = await confirmLocalFileAction("Allow Reader to read this source?",
          label, "Allow once", scoped, "cancelled");
        if (!isCurrent() || allowed === "cancelled") return {status:"cancelled"};
        if (!allowed) return {status:"declined"};
      } catch {
        return {status:scoped.aborted ? "cancelled" : "unavailable"};
      }
      let used = false;
      return {status:"approved", signal:scoped, async read() {
        if (used || !isCurrent()) throw homeReadError("STALE_REQUEST", "The source review has ended");
        used = true;
        const result = await readLocalFeed(selected.file);
        scoped.throwIfAborted();
        if (!current()) throw homeReadError("STALE_REQUEST", "The source review has ended");
        if (!result.ok) throw homeReadError(result.code, "Could not read the approved source");
        return result.text;
      }};
    },
  });
}

// Bind once per live app generation, in the trusted Foundation. The app's
// mailbox never supplies these callbacks. current() resolves only metadata for
// the active selection and original input; it must not read file content.
// read() must revalidate this exact request and version at the storage read,
// obey its signal and byte limit, and return a fresh Uint8Array or reject.
export function homeFileReadGate(siteLifetime) {
  let pending = false;
  return function bindHomeFileRead({subject, appName, generation, lifetime, current, read}) {
    if (typeof subject !== "string" || !subject || typeof appName !== "string" || !appName ||
        generation == null || !(lifetime instanceof AbortSignal) ||
        typeof current !== "function" || typeof read !== "function") {
      throw homeReadError("UNSUPPORTED_CAPABILITY", "File confirmation is unavailable");
    }
    let lastRequestId = 0;
    return async function requestHomeFileRead({candidateId, requestId, maxBytes, signal}) {
      const stale = () => homeReadError("STALE_REQUEST", "The file selection has changed. Select it again.");
      const denied = () => homeReadError("DENIED", "File read was not allowed");
      if (!isSecureContext || self !== top || typeof globalThis.HTMLDialogElement?.prototype.showModal !== "function") {
        throw homeReadError("UNSUPPORTED_CAPABILITY", "File confirmation is unavailable");
      }
      if (!Number.isSafeInteger(requestId) || requestId <= lastRequestId ||
          typeof candidateId !== "string" || !candidateId || candidateId.length > 256 ||
          !Number.isSafeInteger(maxBytes) || maxBytes < 1 || maxBytes > LOCAL_DOCUMENT_LIMIT ||
          !(signal instanceof AbortSignal)) throw stale();
      if (pending || document.querySelector("dialog[open]")) throw homeReadError("BUSY", "Another confirmation is open");
      const retired = new AbortController();
      const timeout = AbortSignal.timeout(60000);
      const active = AbortSignal.any([siteLifetime, lifetime, signal, retired.signal, timeout]);
      const watch = new AbortController();
      const checkActive = () => {
        if (active.aborted || document.visibilityState !== "visible") throw stale();
      };
      const snapshot = () => {
        const selection = current(candidateId, requestId);
        if (!selection || selection.subject !== subject || selection.generation !== generation ||
            selection.candidateId !== candidateId || selection.requestId !== requestId ||
            typeof selection.version !== "string" || !selection.version) throw stale();
        return selection;
      };
      checkActive();
      const {name, location, version, gesture} = snapshot();
      if (typeof name !== "string" || !name || name.length > 255 ||
          /[\\/\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069]/u.test(name)) throw stale();
      if (location !== undefined && (typeof location !== "string" || location.length > 512 ||
          !location.endsWith("/" + name) || location.split("/").some(part => !part || part.startsWith(".")) ||
          /[\\\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069]/u.test(location))) throw stale();
      if (typeof gesture !== "function" || !gesture()) throw denied();
      lastRequestId = requestId;
      pending = true;
      try {
        document.addEventListener("visibilitychange", () => {
          if (document.visibilityState !== "visible") retired.abort(stale());
        }, {signal:watch.signal});
        window.addEventListener("pagehide", () => retired.abort(stale()), {signal:watch.signal});
        const checkSelection = () => {
          checkActive();
          const next = snapshot();
          if (next.version !== version || next.name !== name || next.location !== location || next.gesture !== gesture) throw stale();
        };
        const allowed = await confirmLocalFileAction(`Allow ${appName} to read this file?`, location ?? name, "Allow once", active).catch(error => {
          checkActive();
          throw error;
        });
        if (!allowed) throw denied();
        checkSelection();
        const bytes = await read({subject, generation, candidateId, requestId, version, maxBytes, signal:active});
        checkSelection();
        if (!(bytes instanceof Uint8Array) || !bytes.byteLength || bytes.byteLength > maxBytes) {
          throw homeReadError("INVALID_FILE", "Invalid file contents");
        }
        return bytes;
      } finally {
        watch.abort();
        pending = false;
      }
    };
  };
}

// A separate local delivery decision. Keep the cancellation scope live
// through publication, not merely while the prompt is open.
const BOARD_SHARE_PROMPTS = {
  "file-text":"Share this text with Board?",
  "image-item":"Share this image with Board?",
  "history-text":"Share this history item with Board?",
};

function boardShareConfirmation(lifetime) {
  let pending = false;
  return async function confirmBoardShare({kind, name, gesture, signal}, publish) {
    if (!Object.hasOwn(BOARD_SHARE_PROMPTS, kind)) throw homeReadError("INVALID_REQUEST", "Unknown Board share");
    if (!isSecureContext || self !== top || typeof globalThis.HTMLDialogElement?.prototype.showModal !== "function") {
      throw homeReadError("UNSUPPORTED_CAPABILITY", "Board confirmation is unavailable");
    }
    if (pending || document.querySelector("dialog[open]")) throw homeReadError("BUSY", "Another confirmation is open");
    const stale = () => homeReadError("STALE_REQUEST",
      kind === "file-text" ? "The file share selection changed" : "The Board share selection changed");
    const retired = new AbortController();
    const active = AbortSignal.any([lifetime, signal, retired.signal, AbortSignal.timeout(60000)]);
    const visible = () => !active.aborted && document.visibilityState === "visible";
    if (!visible() || typeof gesture !== "function" || !gesture()) throw stale();
    const watch = new AbortController();
    pending = true;
    try {
      document.addEventListener("visibilitychange", () => {
        if (!visible()) retired.abort(stale());
      }, {signal:watch.signal});
      window.addEventListener("pagehide", () => retired.abort(stale()), {signal:watch.signal});
      const allowed = await confirmLocalFileAction(BOARD_SHARE_PROMPTS[kind], name ?? "", "Share once", active);
      if (!allowed) throw homeReadError("DENIED", kind === "file-text" ? "File share was not allowed" : "Board share was not allowed");
      if (!visible()) throw stale();
      return await publish(active);
    } finally {
      watch.abort();
      pending = false;
    }
  };
}

const epubUnavailable = () => Object.assign(new Error("EPUB parser unavailable"), {code:"PARSER_UNAVAILABLE"});
const invalidEpub = () => Object.assign(new Error("Invalid local EPUB document"), {code:"INVALID_FILE"});

/** @param {{text?:string,mode?:string,catalog?:unknown,name?:string,bytes?:Uint8Array}} data @param {AbortSignal} signal */
async function parseReader(data, signal) {
  const epub = data.mode === "epub";
  const unavailable = epub ? epubUnavailable
    : () => Object.assign(new Error("Reader unavailable"), {code:"READER_UNAVAILABLE"});
  const invalid = epub ? invalidEpub
    : () => Object.assign(new Error("Invalid local feed"), {code:"INVALID_FILE"});
  let parser, abort;
  try {
    if (signal.aborted) throw epub ? unavailable() : signal.reason;
    try { parser = new Worker("./reader.js", {type:"module"}); }
    catch { throw unavailable(); }
    return await new Promise((resolve, reject) => {
      abort = () => reject(epub ? unavailable() : signal.reason);
      signal.addEventListener("abort", abort, {once:true});
      parser.onmessage = ({data}) => {
        if (data && typeof data === "object") resolve(data);
        else reject(invalid());
      };
      parser.onerror = parser.onmessageerror = event => {
        event.preventDefault();
        reject(unavailable());
      };
      try { parser.postMessage({module:hostModule, ...data}); }
      catch { reject(unavailable()); }
    });
  } finally {
    if (abort) signal.removeEventListener("abort", abort);
    parser?.terminate();
  }
}

/** @param {string} name @param {Uint8Array} bytes @param {AbortSignal} [signal] */
async function parseLocalEpub(name, bytes, signal) {
  if (typeof name !== "string" || !name.length || name.length > 255 ||
      !(bytes instanceof Uint8Array) || !bytes.byteLength || bytes.byteLength > LOCAL_DOCUMENT_LIMIT) {
    throw invalidEpub();
  }
  const timeout = AbortSignal.timeout(6500);
  return parseReader({mode:"epub", name, bytes}, signal ? AbortSignal.any([signal, timeout]) : timeout);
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
  get parseLocalEpub() {
    if (!(hostModule instanceof WebAssembly.Module) || typeof hostBindings.parse_local_epub !== "function") return undefined;
    const available = WebAssembly.Module.exports(hostModule)
      .some(entry => entry.kind === "function" && entry.name === "parse_local_epub");
    return available ? parseLocalEpub : undefined;
  },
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
 * App actions arrive through Rune's live, revision-bound DOM events.
 * @param {(message:string) => void} warn
 * @param {(message:string) => void} fail
 * @param {LocalReaderSources} [readerSources] trusted local registration mode
 */
export async function launch(warn, fail, readerSources) {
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
    const lifetime = new AbortController();
    const timeout = setTimeout(() => stop(), 45000);
    function stop() {
      if (stopped) return;
      stopped = true;
      lifetime.abort();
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
    const confirmBoardShare = boardShareConfirmation(lifetime.signal);
    const confirmBoardItemShare = offer => new Promise((resolve, reject) => {
      const hold = signal => new Promise(release => {
        const finish = () => {
          signal.removeEventListener("abort", finish);
          release();
        };
        if (signal.aborted) { finish(); return; }
        signal.addEventListener("abort", finish, {once:true});
        resolve({kind:offer.kind, request:offer.request, signal, finish});
      });
      confirmBoardShare(offer, hold).then(() => resolve(undefined), error => {
        if (error?.code === "DENIED" || offer.signal.aborted) resolve(undefined);
        else reject(error);
      });
    });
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
      {...resources, bindHomeFileRead:homeFileReadGate(lifetime.signal),
        readerSourcePicker:typeof readerSources === "object" && readerSources !== null && "selection" in readerSources,
        readerResourceReview:localReaderReview(readerSources, lifetime.signal),
        createImageShareAdapter, confirmBoardItemShare,
        confirmFilesBoardShare:(offer, publish) => confirmBoardShare({...offer, kind:"file-text"}, publish)},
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
