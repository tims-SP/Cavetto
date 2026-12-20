// Spec: docs/specs/dev-runtime-control-plane.md
// A picker belongs to one physical gesture and never runs in application JS.
// The browser retains the path. Consumers get only a file or bounded text.

const MAX_FEED_BYTES = 2 * 1024 * 1024;
const FEED_EXTENSIONS = ["xml", "rss", "atom"];
let latestInput;
let activeChooser;
let gestureNumber = 0;
let claimedNumber = 0;

function rememberInput(event) {
  latestInput = undefined;
  if (event.isTrusted && (event.type === "pointerdown" || event.type === "pointercancel" ||
      (event.type === "keydown" && !event.repeat))) gestureNumber++;
  if (!event.isTrusted || event.defaultPrevented || event.repeat || event.isComposing ||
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

export function trackFileGestures() {
  for (const type of ["pointerdown", "pointerup", "pointercancel", "click", "keydown", "keyup"]) {
    window.addEventListener(type, rememberInput, {capture:true});
  }
}

// Claim synchronously, while the original DOM event is being dispatched.
// A later RPC or replay cannot borrow navigator.userActivation from this click.
export function fileGesture(events) {
  const token = latestInput;
  const first = events[0];
  if (!token?.event?.eventPhase || token.number === claimedNumber ||
      events.length !== 1 || first.event_type !== "click" ||
      first.phase !== "target" || first.origin_node_id != null || !navigator.userActivation?.isActive) return;
  token.event = null;
  claimedNumber = token.number;
  let used = false;
  return () => {
    if (used || gestureNumber !== token.number || document.visibilityState !== "visible" ||
        !navigator.userActivation?.isActive) {
      return false;
    }
    used = true;
    return true;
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
    activeChooser = input;
    const timer = setTimeout(() => finish({code:"TIMEOUT"}), 120000);
    function finish(value) {
      if (activeChooser !== input) return;
      clearTimeout(timer);
      activeChooser = undefined;
      input.remove();
      resolve(value);
    }
    cancel = () => finish({code:"CANCELLED"});
    input.addEventListener("cancel", cancel, {once:true});
    input.addEventListener("change", () => {
      finish(input.files?.length === 1 ? {file:input.files[0]} : {code:"CANCELLED"});
    }, {once:true});
    try {
      document.body.appendChild(input);
      if (input.showPicker) input.showPicker();
      else input.click();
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
  if (!file.name.includes(".") || !FEED_EXTENSIONS.includes(file.name.split(".").pop().toLowerCase()) ||
      !file.size) return {ok:false, code:"INVALID_FILE"};
  if (file.size > MAX_FEED_BYTES) return {ok:false, code:"TOO_LARGE"};
  let data;
  try { data = await file.arrayBuffer(); }
  catch { return {ok:false, code:"IO_ERROR"}; }
  if (data.byteLength !== file.size) return {ok:false, code:"IO_ERROR"};
  let text;
  try { text = new TextDecoder("utf-8", {fatal:true}).decode(data); }
  catch { return {ok:false, code:"INVALID_FILE"}; }
  const code = validateFeedText(text);
  return code ? {ok:false, code} : {ok:true, text};
}
