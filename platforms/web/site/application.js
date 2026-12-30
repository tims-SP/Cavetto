// Spec: docs/specs/runtime-and-core.md. Native ES modules with generated
// wasm-bindgen declarations. The page only wires Host events and resources.
import releases from "./apps/releases.js";
import init, {
  CavettoCaptions, cavetto_web_commit_batch, cavetto_web_snapshot,
  cavetto_web_start, cavetto_web_validate_batches, parse_local_feed,
} from "./pkg/cavetto_rune_web_host.js";
import * as hostBindings from "./pkg/cavetto_rune_web_host.js";
import { createImageShareAdapter } from "./cavetto-image-sharing.js";
import { readBoardFiles, prepareBoardShare, prepareBoardRemoval, sharedTextOrdinal, filesBoardMessage } from "./cavetto-files-sharing.js";
import { prepareEngine, SpiderMonkeyWorker } from "./cavetto-spidermonkey.js";
import { filesWebDAV } from "./files-webdav.js";
import { siteFeed } from "./reader-feed.js";
import { appCatalog } from "./app-catalog.js";
import { registerSiteFeed } from "./reader-session.js";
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

const LOCAL_DOCUMENT_LIMIT = 32 << 20;

const homeReadError = (code, message) => Object.assign(new Error(message), {code});

function confirmLocalFileAction(heading, name, action, signal, download = undefined) {
  return new Promise((resolve, reject) => {
    const dialog = document.createElement("dialog");
    const title = document.createElement("h2");
    const file = document.createElement("p");
    const actions = document.createElement("footer");
    const deny = document.createElement("button");
    const allow = document.createElement(download ? "a" : "button");
    const events = new AbortController();
    const on = (node, type, callback) => node.addEventListener(type, callback, {signal:events.signal});
    let committed = false;
    if (download) {
      dialog.id = "local-file-download";
      allow.setAttribute("href", "");
      allow.setAttribute("download", name);
      for (const type of ["auxclick", "contextmenu", "dragstart"]) {
        on(allow, type, event => event.preventDefault());
      }
    }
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
      if (committed || events.signal.aborted) return;
      if (download) allow.removeAttribute("href");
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
      finish(false);
    });
    on(dialog, "close", () => finish(false));
    on(deny, "click", () => finish(false));
    on(allow, "click", event => {
      if (!download) {
        if (event.isTrusted && event.button === 0 && dialog.open) finish(true);
        return;
      }
      if (committed || !event.isTrusted || event.button !== 0 || event.defaultPrevented ||
          event.ctrlKey || event.altKey || event.metaKey || event.shiftKey ||
          !dialog.open || !dialog.isConnected || signal.aborted || !navigator.userActivation?.isActive) {
        event.preventDefault();
        return;
      }
      let url;
      try {
        const content = download();
        if ((typeof content !== "string" && !(content instanceof Uint8Array)) || signal.aborted) throw new Error();
        const type = name.endsWith(".png") ? "image/png" :
          content instanceof Uint8Array ? "text/markdown;charset=utf-8" : "text/plain;charset=utf-8";
        url = URL.createObjectURL(new Blob([content], {type}));
        allow.setAttribute("href", url);
        setTimeout(() => URL.revokeObjectURL(url), 60000);
        committed = true;
        setTimeout(() => {
          committed = false;
          finish(!event.defaultPrevented);
        }, 0);
      } catch {
        event.preventDefault();
        committed = false;
        finish(false);
        if (url) URL.revokeObjectURL(url);
      }
    });
    document.body.append(dialog);
    try { dialog.showModal(); }
    catch { finish(false, homeReadError("UNSUPPORTED_CAPABILITY", "File confirmation is unavailable")); }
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
      const {name, location, version, gesture, sizeAfterRead} = snapshot();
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
          if (next.version !== version || next.name !== name || next.location !== location ||
              next.gesture !== gesture || next.sizeAfterRead !== sizeAfterRead) throw stale();
        };
        const heading = sizeAfterRead
          ? "Allow Files to read this older PNG? The browser may need to read the whole file before checking the 32 MiB preview limit."
          : `Allow ${appName} to read this file?`;
        const allowed = await confirmLocalFileAction(heading, location ?? name, "Allow once", active).catch(error => {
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

function filesDownloadConfirmation(lifetime) {
  let pending = false;
  return async function confirmFilesDownload({name, gesture, signal, current} = {}) {
    const markdown = typeof name === "string" && /^excerpt-[0-9a-f]{12}\.md$/.test(name);
    const png = typeof name === "string" && /^image-[0-9a-f]{16}\.png$/.test(name);
    if (pending || typeof name !== "string" || !(png || markdown || /^(?:article|excerpt)-[0-9a-f]{16}\.txt$/.test(name)) ||
        typeof gesture !== "function" || typeof current !== "function" || !(signal instanceof AbortSignal) ||
        typeof globalThis.HTMLDialogElement?.prototype.showModal !== "function" ||
        document.querySelector("dialog[open]")) return false;
    const watch = new AbortController();
    pending = true;
    try {
      const retired = new AbortController();
      const active = AbortSignal.any([lifetime, signal, retired.signal, AbortSignal.timeout(60000)]);
      const ready = () => !active.aborted && isSecureContext && self === top &&
        document.visibilityState === "visible" && document.hasFocus();
      const retire = () => retired.abort();
      window.addEventListener("blur", retire, {signal:watch.signal});
      window.addEventListener("pagehide", retire, {signal:watch.signal});
      document.addEventListener("visibilitychange", () => {
        if (!ready()) retire();
      }, {signal:watch.signal});
      if (!ready() || gesture() !== true) return false;
      const content = current();
      const limit = png ? LOCAL_DOCUMENT_LIMIT : 64 * 1024;
      if (markdown || png) {
        if (!(content instanceof Uint8Array) || !content.byteLength || content.byteLength > limit) return false;
      } else if (typeof content !== "string") return false;
      if (!ready() || document.querySelector("dialog[open]")) return false;
      const heading = png ? "Download the full PNG shown in the preview?" :
        markdown ? "Download this Markdown excerpt?" : "Download this preview as a text file?";
      return await confirmLocalFileAction(heading, name, "Download once", active,
        () => ready() && current() === content ? content : undefined);
    } catch {
      return false;
    } finally {
      watch.abort();
      pending = false;
    }
  };
}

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
/** @param {Uint8Array} bytes @param {Uint8Array | undefined} key @param {AbortSignal} signal @param {2} [mode] */
async function cavetto_web_verify_app(bytes, key, signal, mode) {
  signal.throwIfAborted();
  const catalog = mode === 2;
  if (catalog) {
    if (key !== undefined || !(bytes instanceof Uint8Array) || !bytes.byteLength ||
        bytes.byteLength > (512 << 10)) throw Error("Invalid catalog input");
  } else if (mode !== undefined || !(bytes instanceof Uint8Array) || !(key instanceof Uint8Array) ||
      key.byteLength !== 32 || bytes.byteLength <= 64 ||
      bytes.byteLength > (32 << 20) + 64) throw Error("Invalid release input");
  const worker = new Worker("./verify-app.js", {type:"module"});
  const failed = () => Error("Could not verify the selected application");
  let timer, abort;
  try {
    return await new Promise((resolve, reject) => {
      abort = () => reject(signal.reason);
      signal.addEventListener("abort", abort, {once:true});
      timer = setTimeout(() => reject(failed()), 15000);
      worker.onerror = worker.onmessageerror = () => reject(failed());
      worker.onmessage = ({data}) => data ? resolve(data) : reject(failed());
      if (catalog) worker.postMessage({mode:2, bytes}, [bytes.buffer]);
      else if (key !== undefined) worker.postMessage({bytes, key}, [bytes.buffer, key.buffer]);
      else reject(failed());
    });
  } finally {
    clearTimeout(timer);
    if (abort) signal.removeEventListener("abort", abort);
    worker.terminate();
  }
}

// Reads and Worker tasks can outlive the command that started them. The
// page owns their cancellation and waits for cleanup before releasing its lock.
function workspaceResources(lifetime, pending) {
  const active = deadline => deadline ? AbortSignal.any([deadline, lifetime]) : lifetime;
  function track(task) {
    pending.add(task);
    const done = () => pending.delete(task);
    task.then(done, done);
    return task;
  }
  const functions = new Set(hostModule instanceof WebAssembly.Module
    ? WebAssembly.Module.exports(hostModule).filter(entry => entry.kind === "function").map(entry => entry.name)
    : []);
  const canSelectOpml = typeof hostBindings.preview_local_opml === "function" &&
    typeof hostBindings.export_local_opml === "function" &&
    functions.has("preview_local_opml") && functions.has("export_local_opml");
  const epub = typeof hostBindings.parse_local_epub === "function" && functions.has("parse_local_epub");
  const parseFeed = (text, deadline) => track(parseReader({text}, active(deadline)));
  return {
    boardArticleEdit:true,
    canSelectFeed:true,
    filesWebDAV,
    siteFeed:siteFeed(lifetime, confirmLocalFileAction, track), registerSiteFeed,
    providerSignal:active,
    packageReview:(store, digest, open, pickerProtocol) => packageReview(store, digest, {
      verify:(bytes, key, signal) => track(cavetto_web_verify_app(bytes, key, active(signal))),
      catalog:appCatalog(lifetime, (bytes, signal) =>
        track(cavetto_web_verify_app(bytes, undefined, signal, 2)), digest),
      open, hostModule, track, parseFeed, pickerProtocol, trackPicker:trackFileGestures,
    }),
    bundle:(name, deadline) => track(bundle(name, active(deadline))),
    parseFeed,
    parseLocalEpub:epub ? (name, bytes, deadline) =>
      track(parseLocalEpub(name, bytes, active(deadline))) : undefined,
    canSelectOpml,
    previewOpml:(text, catalog, deadline) => track(parseReader({mode:"preview-opml", text, catalog}, active(deadline))),
    exportOpml:(catalog, name, deadline) => track(parseReader({mode:"export-opml", catalog, name}, active(deadline))),
    async open(deadline) {
      const signal = active(deadline);
      // If one read fails, the other response body may still be draining.
      const [shell, xml] = await Promise.all([
        track(bundle("shell.js", signal)),
        track(asset("/welcome.xml", signal).then(response => response.text())),
      ]);
      const feed = await track(parseReader({text:xml}, signal));
      return {...shell, feed, feedSource:"welcome", opmlAvailable:canSelectOpml, hasDeck:true, videoEngine:"static"};
    },
  };
}

// Rune's painted bounds are already intersected with ancestor clips. Require
// both controls strictly inside the scrollport so a clipped edge doesn't count.
function visibleTogether(root, canvas, viewport, targets) {
  // Pinch zoom can hide an edge even when the center is still on the
  // canvas. Keep the reminder if a native site overlay may cover the row.
  const visual = window.visualViewport;
  if (!visual || !canvas?.isConnected || !document.hasFocus() ||
      document.querySelector("#startup:not([hidden]), #notice:not([hidden]), dialog[open]")) return false;
  const box = canvas.getBoundingClientRect();
  if (box.left !== 0 || box.top !== 0 || box.width !== innerWidth || box.height !== innerHeight) return false;
  const found = new Map(), boxes = [];
  function visit(node, inside, parent) {
    if (!node?.states?.visible) return true;
    const target = targets.find(item => item.id === node.id);
    if (node.id === viewport || target) {
      if (found.has(node.id) || (target && !inside)) return false;
      found.set(node.id, node.bounds);
      if (target) boxes.push(node.bounds);
      if (target?.withParent) boxes.push(parent?.bounds);
    }
    return (node.children ?? []).every(child => visit(child, inside || node.id === viewport, node));
  }
  if (!visit(root, false) || found.size !== targets.length + 1) return false;
  const view = found.get(viewport);
  if (view?.coordinateSpace !== "window-logical") return false;
  return boxes.every(bounds => {
    if (bounds?.coordinateSpace !== "window-logical") return false;
    const {x, y, width, height} = bounds;
    return width > 0 && height > 0 && x > view.x && y > view.y &&
      x + width < view.x + view.width && y + height < view.y + view.height &&
      x >= visual.offsetLeft && x + width <= visual.offsetLeft + visual.width &&
      y >= visual.offsetTop && y + height <= visual.offsetTop + visual.height &&
      document.elementFromPoint(x + width / 2, y + height / 2) === canvas;
  });
}

// The coordinator emits the original packet by reference. Bind the optional
// acknowledgement to its actual commit, not the application's turn number.
function paintReceipt(signal, generation, canvas) {
  let current;
  const retire = () => { current = undefined; };
  window.addEventListener("visibilitychange", retire, {signal});
  return {
    whenPainted(packet, viewport, targets, confirm) {
      if (!signal.aborted && document.visibilityState === "visible") current = {packet, viewport, targets, confirm};
    },
    committed(packet, raw) {
      const item = current;
      retire();
      if (!item || item.packet !== packet) return;
      try {
        const result = JSON.parse(raw);
        if (result.ok === true && Number.isSafeInteger(result.sceneRevision) && result.sceneRevision > 0) {
          current = {...item, packet:undefined, revision:result.sceneRevision};
        }
      } catch { /* An unread notification can survive a missing receipt. */ }
    },
    drawn(seq, revision, visible) {
      const item = current;
      if (!item?.revision) return;
      if (!visible || revision !== item.revision || document.visibilityState !== "visible") return retire();
      // As in the trial view, Rune may repaint the same revision before
      // the browser callback. Keep one check against the latest draw.
      const scheduled = item.frame !== undefined;
      item.frame = seq;
      if (scheduled) return;
      requestAnimationFrame(() => {
        if (signal.aborted || current !== item) return;
        retire();
        try {
          if (document.visibilityState !== "visible") return;
          const snap = JSON.parse(cavetto_web_snapshot(true));
          if (snap.ok && snap.generation === generation && snap.sceneRevision === revision &&
              snap.frameSeq === item.frame && snap.editPending === false &&
              visibleTogether(snap.gcp?.root, canvas(), item.viewport, item.targets)) item.confirm();
        } catch { /* Optional presentation evidence cannot interrupt input. */ }
      });
    },
  };
}

/**
 * The only application input is Rune's live, revision-bound DOM event.
 * @param {(message:string) => void} warn
 * @param {(message:string) => void} fail
 * @param {AbortSignal} page
 * @param {(pending:Promise<void>) => void} retain
 */
export async function launch(warn, fail, page, retain) {
  const preparation = new AbortController();
  const deadline = AbortSignal.timeout(60000);
  const loading = AbortSignal.any([page, preparation.signal, deadline]);
  // Compilation and generated bindings may not observe an abort until they
  // finish. Offer recovery now, but keep ownership until launch unwinds.
  const expired = () => fail("Opening Cavetto took too long. Check the connection and try again.");
  deadline.addEventListener("abort", expired, {once:true, signal:page});
  try {
    const host = WebAssembly.compileStreaming(asset("/pkg/cavetto_rune_web_host_bg.wasm", loading));
    const [module] = await Promise.all([host, prepareEngine(loading)]);
    loading.throwIfAborted();
    await init({module_or_path:module});
    loading.throwIfAborted();
    hostModule = module;
  } catch (error) {
    preparation.abort();
    throw error;
  } finally {
    deadline.removeEventListener("abort", expired);
  }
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
    const pending = new Map();
    const startupLimit = 32;
    let held = 0;
    const lifetime = new AbortController();
    const signal = AbortSignal.any([page, lifetime.signal]);
    const generation = 1;
    const paint = paintReceipt(signal, generation, canvas);
    const resourceTasks = new Set();
    const cleanupFailures = [];
    let runtime;
    const timeout = setTimeout(stop, 45000);
    function releaseInput(id) {
      const request = pending.get(id);
      if (!request) return;
      // The binding consumes its handle even if the underlying drop traps.
      pending.delete(id);
      if (request.held) held--;
      try { request.input.free(); }
      catch (error) { cleanupFailures.push(error); }
      return request;
    }
    async function closeWorkspace() {
      for (const id of pending.keys()) releaseInput(id);
      try { await runtime?.closeWorkspace(); }
      catch (error) { cleanupFailures.push(error); }
      // A queued turn can register work during close, including follow-up cleanup.
      while (resourceTasks.size) await Promise.allSettled(resourceTasks);
      if (cleanupFailures.length) throw cleanupFailures[0];
    }
    function stop() {
      if (lifetime.signal.aborted) return;
      lifetime.abort();
      clearTimeout(timeout);
      // Rune can deliver an input during host startup, before a workspace
      // exists. A failed release still owns the writer lock until pagehide.
      if (runtime || pending.size || cleanupFailures.length) retain(closeWorkspace());
      if (!running) reject(new Error("The workspace could not start"));
      else if (!page.aborted) fail("Cavetto stopped. Reopen the workspace to recover your saved changes.");
    }
    function send(command) {
      try { runtime.postMessage(command); }
      catch { stop(); }
    }
    function checkFrame() {
      if (!signal.aborted && !running && ready > 0 && painted >= ready) {
        submitRanges();
        if (signal.aborted) return;
        running = true;
        clearTimeout(timeout);
        resolve();
      }
    }
    page.addEventListener("abort", stop, {signal:lifetime.signal});
    window.addEventListener("runepanic", stop, {signal});
    window.__cavettoWebHostOnFrame = (_seq, revision, visible) => {
      if (signal.aborted) return;
      const drawn = Number(revision);
      if (visible && !running && (!Number.isSafeInteger(drawn) || drawn < 0)) return stop();
      if (visible) painted = drawn;
      paint.drawn(Number(_seq), drawn, visible);
      queueMicrotask(() => {
        if (signal.aborted) return;
        try { runtime.mediaFrame(); }
        catch { return stop(); }
        checkFrame();
      });
    };
    function rangeOnly(events) {
      return Array.isArray(events) && events.length > 0 && events.every(event => event?.event_type === "rangechange");
    }
    // Rune can report several views of one list before its first visible
    // frame. Its latest request is the only one with a live retry callback.
    function holdRange(request, events) {
      if (!rangeOnly(events)) return false;
      const target = events[0].target_node_id;
      if (Number.isSafeInteger(target)) {
        request.target = target;
        for (const [prior, other] of pending) {
          if (other.held && other.target === target) releaseInput(prior);
        }
      }
      if (signal.aborted || cleanupFailures.length || pending.size > startupLimit) return false;
      request.held = true;
      held++;
      return true;
    }
    function submitRanges() {
      if (!held) return;
      // init or the current cmd_result still occupies one coordinator slot.
      for (const [id, request] of pending) {
        if (signal.aborted || pending.size - held >= startupLimit - 1) break;
        if (!request.held) continue;
        request.held = false;
        held--;
        dispatchInput(id, request);
      }
    }
    function dispatchInput(id, request, gesture = undefined) {
      send({
        type:"dispatch_events", id, gesture, expiresAt:performance.now() + 10000,
        resolveInput() {
          signal.throwIfAborted();
          // Only a rejection at the local Scene boundary proves that the
          // application never received this input. Never replay an old hit.
          try {
            const events = JSON.parse(request.input.resolve());
            if (request.startupRange && !rangeOnly(events)) throw new Error("Invalid startup list range");
            return events;
          } catch (error) {
            request.stale = error === "Stale input revision or binding";
            throw error;
          }
        },
      });
    }
    let sequence = 0;
    window.__cavettoWebHostOnEvents = (json, input) => {
      const id = ++sequence;
      const request = {input, stale:false, startupRange:!running};
      pending.set(id, request);
      if (!running || signal.aborted) {
        // Never retain a gesture, edit, mixed chain or synthetic event.
        if (!signal.aborted && typeof input?.resolve === "function") {
          try { if (holdRange(request, JSON.parse(json))) return; }
          catch { /* A malformed observation cannot be queued. */ }
        }
        releaseInput(id);
        if (cleanupFailures.length) return stop();
        return;
      }
      let gesture;
      try { gesture = fileGesture(JSON.parse(json)); }
      catch {
        releaseInput(id);
        if (cleanupFailures.length) return stop();
        warn("Could not prepare this input. Check the current view and try again.");
        return;
      }
      dispatchInput(id, request, gesture);
    };
    const confirmBoardShare = boardShareConfirmation(signal);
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
    try {
      cavetto_web_start(innerWidth, innerHeight, BigInt(generation));
      if (signal.aborted) return stop();
      const supported = Array.isArray(frame().mediaSlots);
      if (signal.aborted) return stop();
      runtime = new SpiderMonkeyWorker(
        (batches, reset) => {
          signal.throwIfAborted();
          return cavetto_web_validate_batches(JSON.stringify(batches), reset);
        },
        {
          supported,
          captions:CavettoCaptions,
          frame:() => signal.aborted ? {} : ({snapshot:frame(), canvas:canvas()?.getBoundingClientRect()}),
          report({phase}) {
            if (!signal.aborted && navigator.mediaSession) {
              navigator.mediaSession.playbackState = phase === "playing" ? "playing" :
                phase === "paused" ? "paused" : "none";
            }
          },
        },
        {...workspaceResources(signal, resourceTasks),
          whenPainted:paint.whenPainted,
          bindHomeFileRead:homeFileReadGate(signal),
          confirmFilesDownload:filesDownloadConfirmation(signal),
          createImageShareAdapter, confirmBoardItemShare,
          readBoardFiles, prepareBoardShare, prepareBoardRemoval, sharedTextOrdinal, filesBoardMessage,
          confirmFilesBoardShare:(offer, publish) => confirmBoardShare({...offer, kind:"file-text"}, publish)},
      );
    } catch { return stop(); }
    runtime.onerror = stop;
    runtime.onmessage = ({data}) => {
      if (signal.aborted) return stop();
      if (data.type === "emit") {
        try {
          const result = cavetto_web_commit_batch(JSON.stringify(data.batchJson));
          paint.committed(data.batchJson, result);
        }
        catch { return stop(); }
      } else if (data.type === "ready") {
        if (data.proof?.instances !== 8 || !Number.isSafeInteger(data.proof.revision) ||
            data.proof.revision <= 0) return stop();
        ready = data.proof.revision;
        checkFrame();
      } else if (data.type === "cmd_result") {
        const request = releaseInput(data.id);
        if (cleanupFailures.length) return stop();
        if (running) submitRanges();
        // Stale list observations ask Rune for a fresh measurement. There
        // is no user action to repeat.
        if (!data.ok && !data.providerStopped && !(request?.startupRange && request.stale)) {
          warn(request?.stale
            ? "This action was not applied. Wait for the screen to finish updating, then check your input and try again."
            : "The action could not finish. Check the current view before trying again.");
        }
      }
      if (data.type === "provider_stopped" || data.providerStopped) {
        warn("An app stopped. You can keep using other apps. Reload the page to restart it.");
      }
    };
    send({type:"init"});
  });
}
