// Spec: docs/specs/node-compat.md
// Each realm installs exactly one implementation per builtin, before application evaluation.
globalThis.global = globalThis;
globalThis.process = __CAVETTO_WEB__ ? require("./pure-process.cjs") : require("./process.cjs");
globalThis.queueMicrotask = require("./async-context.cjs").queueMicrotask;
Object.defineProperty(globalThis.queueMicrotask,"name",{value:"queueMicrotask",configurable:true});
Object.defineProperty(globalThis,Symbol.toStringTag,{value:"global",configurable:true});
Object.defineProperty(globalThis.process,Symbol.toStringTag,{value:"process",writable:true});
if (__CAVETTO_WEB__) {
  require("./local-timers.ts").installTimerGlobals();
  process.getActiveResourcesInfo = require("./web-timers.ts").activeResources;
} else Object.assign(globalThis, require("./timers.cjs"));
const buffer = require("buffer");
// buffer@6 closes over its own from(), bypassing the Node ArrayBuffer checks.
function validateSize(size) {
  if (typeof size === "number" && (!Number.isFinite(size) || size < 0 || size > Number.MAX_SAFE_INTEGER)) throw require('./buffer-read.ts').outOfRange("size",">= 0 && <= 9007199254740991",size);
}
function legacyBuffer(target,args) {
  if (typeof args[0] === "number" && typeof args[1] === "string") throw Object.assign(TypeError('The "string" argument must be of type string. Received '+require('./argument-errors.ts').received(args[0])),{code:"ERR_INVALID_ARG_TYPE"});
  validateSize(args[0]);
  if (args[0] instanceof ArrayBuffer) return target.from(...args);
  return Reflect.apply(target,undefined,args);
}
buffer.Buffer = new Proxy(buffer.Buffer,{
  apply(target,receiver,args) { return legacyBuffer(target,args); },
  construct:legacyBuffer,
});
{
  const sizes = {
    apply(target,receiver,args) {
      validateSize(args[0]);
      return Reflect.apply(target,receiver,args);
    },
  };
  for (const name of ["alloc","allocUnsafe","allocUnsafeSlow"]) buffer.Buffer[name] = new Proxy(buffer.Buffer[name],sizes);
}
Object.defineProperty(buffer.Buffer,"name",{value:"Buffer",configurable:true});
buffer.Buffer.prototype.constructor = buffer.Buffer;
// buffer@6 enforces its own typed-array cap. The string bound comes from
// JS::MaxStringLength in SpiderMonkey 153 (js/public/String.h).
buffer.kStringMaxLength = 2 ** 30 - 2;
Object.defineProperty(buffer,"constants",{enumerable:true,value:Object.defineProperties({},{
  MAX_LENGTH:{value:buffer.kMaxLength,enumerable:true},
  MAX_STRING_LENGTH:{value:buffer.kStringMaxLength,enumerable:true},
})});
const globals = require("./host-globals.cjs");
globals.installEncoding();
require("./buffer-read.ts").installBufferRead(buffer.Buffer);
require("./buffer-write.ts").installBufferWrite(buffer.Buffer);
require("./buffer-fill.ts").installBufferFill(buffer.Buffer);
require("./buffer-inspect.ts").installBufferInspect(buffer);
const abort = require("./abort.ts");
globalThis.AbortController = abort.AbortController;
globalThis.AbortSignal = abort.AbortSignal;
const url = require("whatwg-url");
globalThis.URL = url.URL;
globalThis.URLSearchParams = url.URLSearchParams;
// crypto loads streams, which capture events.addAbortListener on import.
// Install the protected listener before any Transform can capture a fallback.
const events = require("events");
const eventApi = require("./events.ts");
Object.assign(events, {
  EventEmitterAsyncResource: eventApi.EventEmitterAsyncResource,
  once: eventApi.once, on: eventApi.on, addAbortListener: eventApi.addAbortListener,
  getEventListeners: eventApi.getEventListeners, getMaxListeners: eventApi.getMaxListeners,
  setMaxListeners: eventApi.setMaxListeners,
});
const crypto = require("./crypto.cjs");
globals.installCrypto(crypto);
const perf = __CAVETTO_WEB__ ? require("./web-performance.ts") : require("./performance.ts");
for (const key of ["performance", "Performance", "PerformanceEntry", "PerformanceMark", "PerformanceMeasure",
  "PerformanceObserver", "PerformanceObserverEntryList", "PerformanceResourceTiming"]) {
  globalThis[key] = perf[key];
}
globalThis.console = require("./console.ts").createConsole(globalThis.console);
const optional = require("./optional.cjs");
const path = require("path");
require("./path-compat.ts").installPathCompat(path);
const {matchesGlob}=require("./path-glob.ts");
path.posix.matchesGlob=matchesGlob(false);
path.win32.matchesGlob=matchesGlob(true);
path.matchesGlob=path.posix.matchesGlob;

const {TextEncoderStream, TextDecoderStream} = require("./text-encoding.ts");
// Use the same constructors as Blob.stream() and the Node stream adapters.
const codecs = require("./web-codec.ts");
const web = {...require("./web-streams.ts").streams, TextEncoderStream, TextDecoderStream,
  CompressionStream: codecs.CompressionStream, DecompressionStream: codecs.DecompressionStream};
const binary = require("./binary.ts");
Object.assign(globalThis, web, {Blob: binary.Blob, File: binary.File});
web.ReadableStreamTee = codecs.ReadableStreamTee;
Object.assign(buffer, binary, {atob: globalThis.atob, btoa: globalThis.btoa});
const objectURLs = new Map();
url.URL.createObjectURL = blob => {
  if (!(blob instanceof binary.Blob)) throw Object.assign(new TypeError('Expected a Blob'),{code:'ERR_INVALID_ARG_TYPE'});
  const id = "blob:nodedata:" + crypto.randomUUID();
  objectURLs.set(id,blob);
  return id;
};
url.URL.revokeObjectURL = function(id) {
  if (!arguments.length) throw Object.assign(new TypeError('The "url" argument must be specified'),{code:"ERR_MISSING_ARGS"});
  objectURLs.delete(String(id));
};
require("./legacy-url.ts").installLegacyUrl(require("url"),require("./querystring.cjs"));
buffer.resolveObjectURL = id => {
  const blob=objectURLs.get(id);
  return blob?.slice(0,blob.size,blob.type);
};
const stream = require("stream");
const adapters = require("./stream-adapters.ts");
adapters.installAdapters();
require("./stream-dispose.ts").installStreamDisposal();
const streamState = require("readable-stream/lib/internal/streams/state.js");
const streamUtils = require("readable-stream/lib/internal/streams/utils.js");
streamState.setDefaultHighWaterMark(false,65536);
Object.assign(stream,{
  getDefaultHighWaterMark:streamState.getDefaultHighWaterMark,
  setDefaultHighWaterMark:streamState.setDefaultHighWaterMark,
  isDestroyed:streamUtils.isDestroyed, isWritable:streamUtils.isWritable,
  duplexPair:adapters.duplexPair,
});
const streamPromises = require("./stream-promises.cjs");
const readline = require("./readline.ts");

const util = Object.assign(require("util"),require("./handled-promise.ts"),{getCallSites:require("./call-sites.ts").getCallSites});
const formatting = require("./util-format.ts");
const {transferableAbortController,transferableAbortSignal} = require("./signal-transfer.ts");
Object.assign(util,{transferableAbortController,transferableAbortSignal});
Object.assign(util,{aborted:abort.aborted, ...require("./util-diff.ts"),inspect:formatting.inspectValue,format:formatting.format,formatWithOptions:formatting.formatWithOptions});
Object.assign(util, {TextEncoder, TextDecoder, debug:util.debuglog, ...require("./util-functions.ts"), ...require("./util-text.ts"), ...require("./rate-limit.ts"), ...require("./mime.cjs"), ...require("./parse-env.ts"), ...require("@pkgjs/parseargs")});
util.types=require("./util-types.ts").installTypes(util.types);
Object.assign(util.types,{
  isKeyObject:value=>value instanceof crypto.KeyObject,
  isCryptoKey:value=>value instanceof crypto.CryptoKey,
});
const assert = require("./assert-ok.ts").installAssertOk();
util.isDeepStrictEqual = require("assert/build/internal/util/comparisons.js").isDeepStrictEqual;
Object.assign(util,require("./assertions.ts").installAssertions(util.isDeepStrictEqual));
const {createTracing, getEnabledCategories} = require("./trace-events.ts");
Object.defineProperty(optional.os,"EOL",{value:"\n",configurable:true,enumerable:true,writable:false});
// The pinned numeric ABI also serves the Web Worker. Looking up constants
// and error messages never needs a filesystem, socket or process operation.
const {fs: fileCodes, os, extra, systemErrors} = require("./linux-constants.json");
Object.assign(util,require("./system-errors.ts").systemErrors(systemErrors,os.signals));
for (const group of Object.values(os)) if (typeof group === "object") Object.freeze(group);
Object.defineProperty(optional.os,"constants",{value:Object.freeze(os),enumerable:true});
const modules = {
  timers: require("./timers.cjs"), "timers/promises": require("./timer-promises.cjs"),
  "node:sea": require("./sea.ts"), domain: require("./domain.ts").installDomains(),
  tty: require("./tty.ts"), trace_events: {createTracing, getEnabledCategories},
  buffer, events, stream, "stream/promises": streamPromises,
  "stream/web": web, "stream/consumers": require("./stream-consumers.ts"),
  string_decoder: require("./string-decoder.ts"),
  path, "path/posix": path.posix, "path/win32": path.win32, punycode: require("./punycode.cjs"),
  util, "util/types": util.types, sys: util, assert, "assert/strict": assert.strict,
  process: globalThis.process, crypto, url: {...require("url"), ...url, URLPattern:require("./url-pattern.cjs"), ...require("./url-helpers.ts")},
  os: optional.os, diagnostics_channel: optional.diagnostics, async_hooks: optional.async_hooks,
  zlib: __CAVETTO_WEB__ ? require("./zlib.cjs") : require("./zlib-native.cjs"),
  perf_hooks: perf, querystring: require("./querystring.cjs"),
  console: globalThis.console, readline, "readline/promises": readline.promises,
  repl: {...require("./repl.ts")},
  "node:test": require("./test-runner.ts").runner,
  "node:test/reporters": require("./test-reporters.ts"),
  module: Object.assign(require("./module.ts").Module,require("./module.ts")),
};
globalThis.URLPattern = modules.url.URLPattern;
if (__CAVETTO_WEB__) {
  // Web uses the same in-memory Blob, File and signal transfer adapter.
  // Only the native bootstrap provides a histogram clone operation.
  require("./blob-storage.ts").installBlobClone();
  const local = {
    worker_threads: {
      ...require("./thread-main.ts"), ...require("./message-port.ts"), ...require("./clone-policy.ts"),
      BroadcastChannel: require("./broadcast.ts").BroadcastChannel,
      locks: require("./web-locks.ts").localLocks(),
    },
    net: require("./net-address.ts"),
    http: require("./http-headers.ts"),
    http2: require("./http2-settings.ts"),
    tls: {...require("./tls-identity.ts"), ...require("./alpn.ts")},
  };
  for (const [id, keys] of Object.entries(__CAVETTO_WEB_EXPORTS__)) {
    const source = local[id];
    modules[id] = Object.fromEntries(keys.map(key => {
      if (!Object.hasOwn(source,key)) throw new Error("Missing Web builtin export " + id + "." + key);
      return [key,source[key]];
    }));
  }
  const {MessageChannel,MessagePort,BroadcastChannel,locks}=modules.worker_threads;
  Object.defineProperty(globalThis,"navigator",{value:{locks},configurable:true});
  const {Event,EventTarget,CustomEvent,MessageEvent,CloseEvent}=require("./message-events.ts");
  Object.assign(globalThis,{MessageChannel,MessagePort,BroadcastChannel,Event,EventTarget,CustomEvent,MessageEvent,CloseEvent});
} else {
  Object.assign(globalThis.process,require("./stdio.ts").stdio());
  const {Console} = require("./console.ts");
  modules.console = globalThis.console = Object.assign(new Console(process.stdout,process.stderr),{Console});
  Object.assign(buffer,require("./transcode.ts"));
  require("./blob-storage.ts").installBlobClone(require("./histogram.ts").cloneHistogram);
  const fs = require("./fs.cjs");
  const dns = require("./dns.cjs");
  require("./system.cjs")(optional.os,globalThis.process);
  if (typeof process.getuid === "function") require("./process-trace-sigint.ts").installTrace(util,process);
  globalThis.process.kill = require("./process-signals.ts").kill;
  Object.assign(modules, {
    net: require("./net.cjs"), tls: require("./tls.cjs"),
    fs, "fs/promises": fs.promises,
    http: require("./http.cjs"), https: require("./https.cjs"), http2: require("./http2.ts"),
    wasi: require("./wasi.ts"),
    child_process: require("./child-process.ts"),
    cluster: require("./cluster.ts").cluster,
    dgram: require("./dgram.ts"), dns, "dns/promises": dns.promises,
    "node:sqlite": require("./sqlite.ts"), worker_threads: require("./worker-threads.ts"),
  });
  for (const stream of [modules.tty.ReadStream,modules.tty.WriteStream]) {
    Object.setPrototypeOf(stream,modules.net.Socket);
    Object.setPrototypeOf(stream.prototype,modules.net.Socket.prototype);
  }
  const defaults = modules.tls.DEFAULT_CIPHERS;
  if(crypto.constants) crypto.constants = Object.freeze({...crypto.constants,defaultCoreCipherList:defaults});
  globalThis.WebSocket=modules.http.WebSocket;
  const {MessageChannel,MessagePort}=modules.worker_threads;
  const fetch=require("./fetch-timing.ts").observe(require("node-fetch/lib/index.js"),perf.performance);
  Object.assign(globalThis,{MessageChannel,MessagePort,fetch,Headers:fetch.Headers,Request:fetch.Request,Response:fetch.Response});
}
{
  let replBuiltins = modules.module.builtinModules.filter(name=>!name.startsWith("node:")).sort();
  for (const [key,code] of [["builtinModules","DEP0191"],["_builtinLibs","DEP0142"]]) {
    let warned = false;
    Object.defineProperty(modules.repl,key,{
      configurable:true,
      get(){
        if (!warned) {
          warned = true;
          process.emitWarning("repl."+key+" is deprecated. Check module.builtinModules instead","DeprecationWarning",code);
        }
        return replBuiltins;
      },
      set(value){ replBuiltins = value; },
    });
  }
}
modules.constants = Object.assign({}, __CAVETTO_WEB__ ? fileCodes : modules.fs.constants,
  os.errno, os.signals, os.dlopen, os.priority, extra);
if (!__CAVETTO_WEB__) {
  modules.constants.defaultCipherList = modules.constants.defaultCoreCipherList = modules.tls.DEFAULT_CIPHERS;
}
if (Object.keys(modules).length !== modules.module.builtinModules.length ||
    modules.module.builtinModules.some(id => modules[id] == null)) {
  throw new Error("Node registry and host bootstrap disagree");
}
if (!__CAVETTO_WEB__) {
  const {loadDomain} = require("./exception-capture.ts");
  const domain = modules.domain;
  Object.defineProperty(modules,"domain",{enumerable:true,get() {loadDomain(); return domain;}});
}
{
  let warned = false;
  Object.defineProperty(modules,"sys",{enumerable:true,get() {
    if (!warned) {
      warned = true;
      process.emitWarning("sys is deprecated. Use util instead.", "DeprecationWarning", "DEP0025");
    }
    return util;
  }});
}
// Keep internal IDNA conversions separate from access to the deprecated
// builtin. Node 24 exposes the 2.1.0 API. The package stays at 2.3.1.
{
  const punycode = modules.punycode;
  let loaded = false;
  Object.defineProperty(modules,"punycode",{enumerable:true,get() {
    if (loaded) return punycode;
    const pending = process.execArgv.includes("--pending-deprecation");
    const shouldWarn = pending || !/(^|[\\/])node_modules[\\/]/.test(process.argv[1] ?? "");
    loaded = true;
    if (shouldWarn) {
      process.emitWarning("The \x60punycode\x60 module is deprecated. Please use a userland alternative instead.", "DeprecationWarning", "DEP0040");
    }
    return punycode;
  }});
}
function nameCustomPromisifiers(modules) {
  const { promisify } = modules.util;
  const custom = promisify.custom;
  const groups = [
    [modules.fs?.exists, "exists"],
    [modules.readline?.Interface?.prototype?.question, "question"],
    [modules.stream?.finished, "finished"],
    [modules.stream?.pipeline, "pipeline"],
    [modules.timers?.setImmediate, "setImmediate"],
    [modules.timers?.setTimeout, "setTimeout"],
    [modules.child_process?.exec, "exec"],
    [modules.child_process?.execFile, "execFile"],
    [modules.http2?.connect, "connect"],
  ];
  // Minification may rename the custom function. Keep the existing function object.
  for (const [fn, name] of groups) {
    if (!fn) continue;
    const customFn = fn[custom];
    if (typeof customFn === "function" && customFn.name !== name) {
      Object.defineProperty(customFn, "name", { value: name, configurable: true });
    }
  }
}
nameCustomPromisifiers(modules);
Object.defineProperty(globalThis, "__cavettoNodeModules", {
  value: Object.freeze(modules), writable: false, configurable: false,
});
const filename=!__CAVETTO_WEB__ && process.argv[1] ? path.resolve(process.argv[1]) : "/app/index.js";
const appRequire=modules.module.createRequire(filename);
Object.defineProperty(globalThis, "require", {value:appRequire});
if (!__CAVETTO_WEB__) {
  require("./module-main.ts").installMainEntries();
  const loader=require("./module-register.ts");
  modules.module.register=loader.register;
  Object.defineProperty(globalThis,"__cavettoImport",{value:loader.importModule});
  require("./process-capabilities.ts").installCapabilities(process,process.arch,Object.keys(modules));
  require("./process-finalization.ts").installFinalization(process);
  const main=new modules.module.Module(".");
  main.filename=filename;
  main.paths=appRequire.resolve.paths("entry");
  appRequire.main=process.mainModule=main;
  process.nextTick(()=>{main.loaded=true;});
}
if (!__CAVETTO_WEB__) {
  const maps=require("./source-map-cache.ts");
  const {rpc}=require("./bridge.cjs");
  maps.installSourceMaps(rpc("entry_map"));
  require("./call-sites.ts").installCallSites(rpc("entry_name"),filename,maps);
  require("./exception-capture.ts").installDomainCallSites(require("./call-sites.ts").getDiagnosticFrames);
  require("./compile-cache-host.ts").setup((op, ...args) => rpc(op, ...args));
  if (process.env.NODE_COMPILE_CACHE && process.env.NODE_DISABLE_COMPILE_CACHE !== "1") {
    modules.module.enableCompileCache();
  }
}
if (__CAVETTO_WEB__) module.exports = require("./web-timers.ts").drive;
