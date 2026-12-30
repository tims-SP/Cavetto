// Spec: docs/specs/node-compat.md
const {rpc} = require("./bridge.cjs");
const {EventEmitter} = require("events");
const {AsyncResource} = require("./async-hooks.cjs");
// Only the native application bootstrap receives this per-instance binding.
const terminateInstance = globalThis.__cavettoNodeExit;
delete globalThis.__cavettoNodeExit;
const {dispatchUncaught,hasUncaughtExceptionCaptureCallback,setUncaughtExceptionCaptureCallback} = require("./exception-capture.ts");
const pending = [];
let draining = false;
function nextTick(fn, ...args) {
  if (typeof fn !== "function") {
    throw Object.assign(new TypeError("callback must be a function"), {code: "ERR_INVALID_ARG_TYPE"});
  }
  pending.push({fn, args, resource: new AsyncResource("TickObject")});
}
// Called by the SpiderMonkey checkpoint before jobs, and after the Promise queue empties.
function drainTicks() {
  if (draining || !pending.length) return false;
  draining = true;
  let i = 0;
  try {
    while (i < pending.length) {
      const {fn, args, resource} = pending[i++];
      try { resource.runInAsyncScope(fn, undefined, ...args); }
      catch (error) { dispatchUncaught(error); }
      finally { resource.emitDestroy(); }
    }
  } finally {
    pending.splice(0, i);
    draining = false;
  }
  return true;
}
Object.defineProperty(globalThis, "__cavettoNodeTicks", {value: drainTicks});

function hrtime(prev) {
  const ns = Math.floor(rpc("now") * 1e6);
  let seconds = Math.floor(ns / 1e9);
  let remainder = ns % 1e9;
  if (prev !== undefined) {
    if (!Array.isArray(prev)) {
      throw Object.assign(new TypeError("expected a [seconds, nanoseconds] pair"), {code:"ERR_INVALID_ARG_TYPE"});
    }
    if (prev.length !== 2) {
      throw Object.assign(new RangeError('The value of "time" is out of range. It must be 2. Received '+prev.length), {code:"ERR_OUT_OF_RANGE"});
    }
    seconds -= prev[0];
    remainder -= prev[1];
    if (remainder < 0) {
      seconds -= 1;
      remainder += 1e9;
    }
  }
  return [seconds, remainder];
}
hrtime.bigint = () => BigInt(Math.floor(rpc("now") * 1e6));

function emitWarning(warning, options = {}, code) {
  const opts = typeof options === "string" ? {type: options, code} : options;
  const error = warning instanceof Error ? warning : Object.assign(new Error(String(warning)), {
    name: opts.type ?? "Warning", code: opts.code, detail: opts.detail,
  });
  nextTick(() => {
    if (!proc.emit("warning", error)) console.warn(String(error));
  });
}
// Rune does not grant applications a native addon ABI. Match Node's
// disabled-addon mode, including rejection before coercing guest arguments.
function dlopen() {
  throw Object.assign(new Error("Cannot load native addon because loading addons is disabled."), {
    code: "ERR_DLOPEN_DISABLED",
  });
}
Object.defineProperty(dlopen,"name",{value:"dlopen",configurable:true});
function getBuiltinModule(id) {
  if (typeof id !== "string") {
    throw Object.assign(new TypeError("expected a module name"), {code: "ERR_INVALID_ARG_TYPE"});
  }
  const builtins = globalThis.__cavettoNodeModules;
  if (!builtins || id.startsWith("node:node:")) return undefined;
  const key = Object.hasOwn(builtins, id) ? id : id.replace(/^node:/, "");
  return Object.hasOwn(builtins, key) ? builtins[key] : undefined;
}
// The working directory is realm-local and always inside the app capability.
let directory = "/";
const proc = Object.assign(new EventEmitter(), {
  features: Object.freeze({tls: true, openssl_is_boringssl: false, rustCryptoExtensions: rpc("native_crypto_extensions")}),
  env: require("./process-env.ts").environment(rpc("env")), execPath: "/cavetto", argv: ["/cavetto",...rpc("entry_argv")], argv0: "cavetto", execArgv: [], platform: "cavetto",
  title: "cavetto",
  release: {name:"node",lts:"Krypton",
    sourceUrl:"https://nodejs.org/download/release/v24.24.0/node-v24.24.0.tar.gz",
    headersUrl:"https://nodejs.org/download/release/v24.24.0/node-v24.24.0-headers.tar.gz"},
  getActiveResourcesInfo:require("./bridge.cjs").activeResources,
  version: "v24.24.0", versions: {node: "24.24.0"}, browser: false,
  ref(value){
    const fn=value?.[Symbol.for('nodejs.ref')]||value?.ref;
    if(typeof fn==='function')Reflect.apply(fn,value,[]);
  },
  unref(value){
    const fn=value?.[Symbol.for('nodejs.unref')]||value?.unref;
    if(typeof fn==='function')Reflect.apply(fn,value,[]);
  },
  loadEnvFile(file='.env'){
    const values=require('./parse-env.ts').parseEnv(require('./fs.cjs').readFileSync(file,'utf8'));
    for(const [key,value] of Object.entries(values)){
      if(!Object.hasOwn(proc.env,key))proc.env[key]=value;
    }
  },
  hasUncaughtExceptionCaptureCallback, setUncaughtExceptionCaptureCallback,
  nextTick, cwd: () => directory,
  chdir(path) {
    if (typeof path !== "string") {
      const description = require("./argument-errors.ts").received(path);
      throw Object.assign(new TypeError('The "directory" argument must be of type string. Received '+description), {code:"ERR_INVALID_ARG_TYPE"});
    }
    const fs = require("./fs.cjs");
    try {
      if (!path) throw Object.assign(new Error(),{code:"ENOENT"});
      const next = fs.realpathSync(require("path").posix.resolve(directory,path));
      if (!fs.statSync(next).isDirectory()) throw Object.assign(new Error(),{code:"ENOTDIR"});
      directory = next;
    } catch (error) {
      const label = {ENOENT:"no such file or directory",ENOTDIR:"not a directory",EACCES:"permission denied"}[error.code];
      if (label) error.message = error.code+": "+label+", chdir '"+directory+"' -> '"+path+"'";
      throw Object.assign(error,{path:directory,dest:path,syscall:"chdir"});
    }
  },
  uptime: () => rpc("now") / 1000, hrtime, emitWarning, getBuiltinModule, dlopen,
});
let exitCode;
let exiting = false;
Object.defineProperty(proc, "_exiting", {get: () => exiting});
Object.defineProperty(proc, "exitCode", {
  enumerable: true,
  get() { return exitCode; },
  set(value) {
    if (value == null) { exitCode = undefined; return; }
    if (typeof value === "string" && value !== "" && !Number.isNaN(Number(value))) {
      value = Number(value);
    }
    if (typeof value !== "number") {
      throw Object.assign(new TypeError('The "code" argument must be of type number.'),
        {code:"ERR_INVALID_ARG_TYPE"});
    }
    if (!Number.isInteger(value)) {
      throw Object.assign(new RangeError('The "code" argument must be an integer.'),
        {code:"ERR_OUT_OF_RANGE"});
    }
    exitCode = value | 0;
  },
});
proc.reallyExit = function reallyExit(code) {
  terminateInstance(code | 0);
};
proc.abort = {abort(){rpc("abort_instance");terminateInstance(134);}}.abort;
proc.exit = function exit(code) {
  if (arguments.length) proc.exitCode = code;
  if (!exiting) {
    exiting = true;
    proc.emit("exit", exitCode ?? 0);
  }
  terminateInstance(exitCode ?? 0);
};
const uid = rpc("uid");
if (uid !== null) proc.getuid = () => rpc("uid");
// Only the native Node host dispatches these events after ticks and jobs.
if (typeof terminateInstance === "function") {
  Object.defineProperties(globalThis,{
    __cavettoNodeUnhandledRejection: {value:(reason,promise)=>proc.emit("unhandledRejection",reason,promise)},
    __cavettoNodeRejectionHandled: {value:(_reason,promise)=>proc.emit("rejectionHandled",promise)},
  });
}
module.exports = proc;
