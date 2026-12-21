// Spec: docs/specs/node-compat.md
type CallSites = typeof import("./call-sites.ts").getDiagnosticFrames;
type Capture = (error:unknown)=>void;
let callback:Capture|null = null;
let domainOrigin:string|undefined;
let reporter:Capture|undefined;
let callSitesGetter:CallSites|undefined;

export function installReporter(write:Capture) { reporter=write; }
export function installDomainCallSites(getter:CallSites) { callSitesGetter=getter; }

export function hasUncaughtExceptionCaptureCallback() { return callback !== null; }
function received(value:unknown) {
  if (value === undefined) return "undefined";
  if (typeof value === "object" && value) return "an instance of "+(value.constructor?.name ?? "Object");
  const repr = typeof value === "string" ? "'"+value+"'" : String(value);
  return "type "+typeof value+" ("+repr+")";
}
export function setUncaughtExceptionCaptureCallback(fn:Capture|null) {
  if (domainOrigin !== undefined) {
    const error = Object.assign(new Error("The `domain` module is in use, which is mutually exclusive with calling process.setUncaughtExceptionCaptureCallback()"),
      {code:"ERR_DOMAIN_CANNOT_SET_UNCAUGHT_EXCEPTION_CAPTURE"});
    error.stack += "\n"+"-".repeat(40)+"\n"+domainOrigin;
    throw error;
  }
  if (fn !== null && typeof fn !== "function") {
    throw Object.assign(new TypeError('The "fn" argument must be of type function or null. Received '+received(fn)),
      {code:"ERR_INVALID_ARG_TYPE"});
  }
  if (fn && callback) {
    throw Object.assign(new Error("`process.setupUncaughtExceptionCapture()` was called while a capture callback was already active"),
      {code:"ERR_UNCAUGHT_EXCEPTION_CAPTURE_ALREADY_SET"});
  }
  callback = fn;
}

// The registry constructs the module eagerly. Exclusivity starts on its
// first public load, not when the bootstrap installs EventEmitter hooks.
export function loadDomain() {
  if (callback) {
    throw Object.assign(new Error("A callback was registered through process.setUncaughtExceptionCaptureCallback(), which is mutually exclusive with using the `domain` module"),
      {code:"ERR_DOMAIN_CALLBACK_NOT_AVAILABLE"});
  }
  domainOrigin ??= captureOrigin();
}

function captureOrigin() {
  try {
    const frames = (callSitesGetter?.() ?? []).map((frame) => {
      const name = typeof frame.functionName === "string" ? frame.functionName : "";
      const script = typeof frame.scriptName === "string" ? frame.scriptName : "";
      return "    at "+(name ? name+" (" : "")+script+":"+frame.lineNumber+":"+frame.columnNumber+(name ? ")" : "");
    });
    if (frames.length) return frames.join("\n");
  } catch {}
  try { return new Error().stack ?? ""; } catch { return ""; }
}

// Only dispatch exceptions escaping the current callback. Continuing the
// same host batch preserves later completion events already dequeued by Rust.
export function dispatchUncaught(error:unknown) {
  process.emit("uncaughtExceptionMonitor",error as Error,"uncaughtException");
  if (callback) callback(error);
  else if (!process.emit("uncaughtException",error as Error,"uncaughtException")) {
    try { reporter?.(error); }
    catch { /* Report I/O must never replace the original exception. */ }
    throw error;
  }
}
