// Spec: docs/specs/dev-runtime-control-plane.md
// A picker belongs to one physical gesture and never runs in application JS.
// The browser retains the path. Consumers get only a file or bounded text.

const MAX_FEED_BYTES = 2 * 1024 * 1024;
const FEED_EXTENSIONS = ["xml", "rss", "atom"];
let latestInput;
let activeChooser;
let gestureNumber = 0;
let claimedNumber = 0;

function retireGesture(event) {
  if (event.type === "visibilitychange" && document.visibilityState === "visible") return;
  // Invalidate both a queued claim and a trailing click from the same input.
  latestInput = undefined;
  claimedNumber = ++gestureNumber;
}

function rememberInput(event) {
  latestInput = undefined;
  if (!event.isTrusted) return;
  if (event.type === "pointercancel") return retireGesture(event);
  if (event.type === "pointerdown" || (event.type === "keydown" && !event.repeat)) gestureNumber++;
  if (event.defaultPrevented || event.repeat || event.isComposing ||
      event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
  if (event.type === "pointerup") {
    if (event.button !== 0 || !event.isPrimary) return;
  } else if (event.type === "click") {
    if (event.button !== 0) return;
  } else if ((event.type !== "keydown" && event.type !== "keyup") ||
             (event.key !== "Enter" && event.key !== " ")) return;
  if (!event.target?.closest?.("canvas[data-rune-canvas], [data-rune-a11y], [data-rune-focus-container]")) return;
  latestInput = {event, number:gestureNumber};
}

export function trackFileGestures(source = window, signal) {
  // A signed app draws into a same-origin, disposable Rune view. The top
  // page observes that view's native events and keeps ownership of consent.
  const owner = source === window ? document : source.document;
  source.addEventListener("pagehide", retireGesture, {signal});
  owner.addEventListener("visibilitychange", retireGesture, {signal});
  for (const type of ["pointerdown", "pointerup", "pointercancel", "click", "keydown", "keyup"]) {
    source.addEventListener(type, rememberInput, {capture:true, signal});
  }
  if (source !== window) {
    const current = () => !signal?.aborted && source.document === owner &&
      source.parent === window && document.activeElement === source.frameElement &&
      owner.visibilityState === "visible";
    return events => {
      if (!current() || latestInput?.event?.target?.ownerDocument !== owner) return;
      const gesture = fileGesture(events);
      if (gesture) return () => current() && gesture();
    };
  }
}

// Claim synchronously, while the original DOM event is being dispatched.
// A later RPC or replay cannot borrow navigator.userActivation from this click.
export function fileGesture(events) {
  const token = latestInput;
  const first = events[0];
  if (!token?.event?.eventPhase || token.number === claimedNumber || self !== top ||
      events.length !== 1 || first.event_type !== "click" ||
      first.phase !== "target" || first.origin_node_id != null || !navigator.userActivation?.isActive) return;
  token.event = null;
  claimedNumber = token.number;
  let used = false;
  return () => {
    if (used) return false;
    used = true;
    return gestureNumber === token.number && document.visibilityState === "visible" &&
      !!navigator.userActivation?.isActive;
  };
}

export function chooseLocalFile(gesture, extensions = FEED_EXTENSIONS) {
  let cancel = () => {};
  const result = new Promise(resolve => {
    if (!gesture?.()) return resolve({code:"DENIED"});
    if (activeChooser) return resolve({code:"BUSY"});
    const input = document.createElement("input");
    input.type = "file";
    input.hidden = true;
    input.accept = extensions.map(ext => "." + ext).join(",");
    const events = new AbortController();
    const options = {signal:events.signal};
    const timeout = 120000;
    const deadline = performance.now() + timeout;
    activeChooser = input;
    const timer = setTimeout(() => finish({code:"TIMEOUT"}), timeout);
    function finish(value) {
      if (activeChooser !== input) return;
      clearTimeout(timer);
      events.abort();
      activeChooser = undefined;
      input.remove();
      resolve(value);
    }
    cancel = () => finish({code:"CANCELLED"});
    document.defaultView?.addEventListener("pagehide", cancel, options);
    input.addEventListener("cancel", cancel, options);
    input.addEventListener("change", () => {
      // A suspended timer can run after the browser returns the selection.
      if (performance.now() >= deadline) return finish({code:"TIMEOUT"});
      finish(input.files?.length === 1 ? {file:input.files[0]} : {code:"CANCELLED"});
    }, options);
    try {
      document.body.appendChild(input);
      // WebKit can consume user activation in showPicker without delivering
      // a file chooser. Use the native input action once, never retry a gesture.
      input.click();
    } catch {
      finish({code:"DENIED"});
    }
  });
  return {cancel, result};
}

export function validateFeedText(text) {
  if (typeof text !== "string" || !text.trim() || /[\x00-\x08\x0b\x0c\x0e-\x1f\ufffe\uffff]/.test(text) ||
      /^\s*-----BEGIN [^\r\n]*PRIVATE KEY-----/.test(text)) return "INVALID_FILE";
  if (new TextEncoder().encode(text).length > MAX_FEED_BYTES) return "TOO_LARGE";
}

export async function readLocalFeed(file) {
  if (file.name.lastIndexOf(".") <= 0 || !FEED_EXTENSIONS.includes(file.name.split(".").pop().toLowerCase()) ||
      !file.size) return {ok:false, code:"INVALID_FILE"};
  if (file.size > MAX_FEED_BYTES) return {ok:false, code:"TOO_LARGE"};
  let data;
  try { data = await file.arrayBuffer(); }
  catch { return {ok:false, code:"IO_ERROR"}; }
  if (data.byteLength !== file.size) return {ok:false, code:"IO_ERROR"};
  let text;
  try { text = new TextDecoder("utf-8", {fatal:true}).decode(data); }
  catch { return {ok:false, code:"INVALID_ENCODING"}; }
  // The decoder stripped one optional BOM. Never accept a second one.
  if (text.startsWith("\ufeff")) return {ok:false, code:"INVALID_CONTENT"};
  const code = validateFeedText(text);
  return code ? {ok:false, code} : {ok:true, text};
}

// Keep the verified recipient and consent outside the app canvas. Neither a
// script-generated event nor a synthetic Host action can approve the dialog.
function confirmRecipient(appId, signal) {
  return new Promise(resolve => {
    const dialog = document.getElementById("cavetto-picker-dialog");
    if (!dialog?.showModal || self !== top) return resolve({code:"UNSUPPORTED_CAPABILITY"});
    if (dialog.open || activeChooser) return resolve({code:"BUSY"});
    const events = new AbortController();
    let choice;
    const on = (node, type, callback) => node.addEventListener(type, callback, {signal:events.signal});
    const finish = result => {
      if (events.signal.aborted) return;
      events.abort();
      // After handing off to the native chooser the dialog may be reused
      // before this choice's cancellation callback runs.
      if (!choice && dialog.open) dialog.close();
      resolve(result);
    };
    on(signal, "abort", () => {
      choice?.cancel();
      finish({code:"TIMEOUT"});
    });
    if (signal.aborted) return finish({code:"TIMEOUT"});
    document.getElementById("cavetto-picker-app").textContent = appId;
    on(dialog, "keydown", event => event.stopPropagation());
    on(dialog, "cancel", event => {
      event.preventDefault();
      finish({code:"CANCELLED"});
    });
    on(document.getElementById("cavetto-picker-cancel"), "click", () => finish({code:"CANCELLED"}));
    on(document.getElementById("cavetto-picker-open"), "click", event => {
      if (!event.isTrusted || event.button !== 0 || !dialog.open || choice) return;
      dialog.close();
      choice = chooseLocalFile(() => document.visibilityState === "visible" &&
        navigator.userActivation?.isActive && !signal.aborted);
      choice.result.then(finish);
    });
    try { dialog.showModal(); }
    catch { finish({code:"UNSUPPORTED_CAPABILITY"}); }
  });
}

// The Worker completes its current input turn before the chooser opens.
// Results return via the same generation's serialized command queue.
export function projectPicker(appId, request, wake, worker, beforeRead) {
  // A page can leave while its Worker and a queued reply are still alive.
  const page = new AbortController();
  const lifetime = AbortSignal.any([worker, page.signal]);
  window.addEventListener("pagehide", () => page.abort(), {once:true, signal:worker});
  let lastId = 0;
  const replies = [];
  lifetime.addEventListener("abort", () => { replies.length = 0; }, {once:true});
  const deliver = (requestId, result) => {
    if (lifetime.aborted) return;
    replies.push({type:"file.picker", requestId, result});
    wake();
  };
  async function select(requestId) {
    const signal = AbortSignal.any([lifetime, AbortSignal.timeout(120000)]);
    const call = (action, text) => request({action, requestId, kind:"feed", text},
      AbortSignal.any([signal, AbortSignal.timeout(6500)]));
    let cancel = true;
    try {
      const admitted = await call("begin");
      if (!admitted.ok) {
        cancel = false;
        return {ok:false, code:admitted.code};
      }
      const chosen = await confirmRecipient(appId, signal);
      if (!chosen.file) return {ok:false, code:chosen.code};
      if (beforeRead && !await beforeRead()) return {ok:false, code:"DENIED"};
      if (signal.aborted) return {ok:false, code:"TIMEOUT"};
      const reading = AbortSignal.any([signal, AbortSignal.timeout(6500)]);
      let onAbort;
      let result;
      try {
        const expired = new Promise(resolve => {
          onAbort = () => resolve({ok:false, code:"TIMEOUT"});
          if (reading.aborted) onAbort();
          else reading.addEventListener("abort", onAbort, {once:true});
        });
        // File reads cannot be cancelled. A late read must not finish admission.
        result = await Promise.race([expired, readLocalFeed(chosen.file)]);
        if (reading.aborted) return {ok:false, code:"TIMEOUT"};
      } finally {
        reading.removeEventListener("abort", onAbort);
      }
      if (!result.ok) return result;
      const confirmed = await call("finish", result.text);
      cancel = false;
      if (signal.aborted) return {ok:false, code:"TIMEOUT"};
      return confirmed.ok ? result : {ok:false, code:confirmed.code};
    } catch (error) {
      return {ok:false, code:signal.aborted || error?.name === "TimeoutError" ? "TIMEOUT" : "IO_ERROR"};
    } finally {
      if (cancel && !lifetime.aborted) {
        // A lost acknowledgement might follow a successful admission.
        await request({action:"cancel", requestId, kind:"feed"},
          AbortSignal.any([lifetime, AbortSignal.timeout(1500)])).catch(() => {});
      }
    }
  }
  return {
    accept(reply) {
      if (!reply || lifetime.aborted) return;
      const {picker} = JSON.parse(reply);
      const id = picker?.requestId;
      if (picker?.kind !== "feed" || !Number.isInteger(id) || id <= lastId || id > 0xffffffff) {
        throw Error("Invalid file selection receipt");
      }
      lastId = id;
      select(id).then(result => deliver(id, result));
    },
    next() {
      const current = replies.shift();
      if (replies.length) wake();
      return current;
    },
  };
}
