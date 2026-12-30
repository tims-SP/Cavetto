// Spec: docs/specs/node-compat.md. Check the capability for every sample.
// Poll virtual paths only, keeping no host directory handle between samples.
import {EventEmitter} from "node:events";
import {watchAbort} from "./event-abort-listener.ts";
import {AsyncResource} from "./async-context.cjs";
import {resolve} from "node:path";
import {Buffer} from "node:buffer";
import {taskAsync, taskSync, watchResources, watchTimers} from "./bridge.cjs";
import {setTimeout, clearTimeout, setImmediate} from "./timers.cjs";

import {matchesGlob} from "./path-glob.ts";
import {received} from "./argument-errors.ts";
import {finishRequest} from "./request-completion.ts";

function makeIgnore(input: unknown): (name: string) => boolean {
  if (input === undefined || input === null) return () => false;
  const list: unknown[] = Array.isArray(input) ? input : [input];
  const matcher = matchesGlob(false);
  const tests: ((name: string) => boolean)[] = [];
  for (const item of list) {
    if (typeof item === "function") {
      tests.push(item as (name: string) => boolean);
    } else if (item instanceof RegExp) {
      const re = new RegExp(item.source, item.flags);
      tests.push(name => { re.lastIndex=0; return re.test(name); });
    } else if (typeof item === "string") {
      if (item.length === 0) {
        throw Object.assign(new TypeError("The \"ignore\" argument must not be empty string"), {
          code: "ERR_INVALID_ARG_VALUE",
        });
      }
      const scoped = item.includes("/");
      tests.push(name => matcher(scoped ? name : name.slice(name.lastIndexOf("/")+1),item));
    } else {
      throw Object.assign(new TypeError(`The "ignore" argument must be a string or function. Received ${received(item)}`), {
        code: "ERR_INVALID_ARG_TYPE",
      });
    }
  }
  if (tests.length === 0) return () => false;
  return (name: string) => tests.some(test => test(name));
}


type Options = {ignore?:unknown, recursive?: boolean, signal?: AbortSignal, encoding?: string, persistent?: boolean, throwIfNoEntry?: boolean};
type WatchPath = string | {readonly unixBytes: string};
type Entry = {
  dev?: number | string; ino?: number | string; size: number | string;
  mtimeNs?: string; mtimeMs?: number; mode: number; file: boolean;
  directory: boolean; symlink: boolean; target?: Entry | null;
};
type Snapshot = [WatchPath, Entry][];
// Keys use one code unit per byte. Only decode for user-visible filenames.
function byteName(path: WatchPath) {
  if (typeof path !== "string") return Buffer.from(path.unixBytes,"base64").toString("latin1");
  return /[^\x00-\x7f]/.test(path) ? Buffer.from(path).toString("latin1") : path;
}
function absoluteKey(path: WatchPath) {
  return path === "" ? "" : resolve("/",byteName(path));
}
function snapshotMap(snapshot: Snapshot) {
  const entries = new Map<string,Entry>();
  for (const [name,entry] of snapshot) entries.set(byteName(name),entry);
  return entries;
}
function sameFile(a: Entry, b: Entry) {
  return a.dev === b.dev && a.ino === b.ino;
}
function unchanged(a?: Entry | null, b?: Entry | null) {
  return a === b || !!a && !!b && sameFile(a,b) && a.size === b.size &&
    a.mtimeNs === b.mtimeNs && a.mtimeMs === b.mtimeMs && a.mode === b.mode;
}
type Change = {eventType: "change" | "rename", filename: string | Buffer};
type Listener = (eventType: Change["eventType"], filename: Change["filename"]) => void;
// Same-app unlinks can happen entirely between two directory snapshots.
// Keep bounded hints, delivered only after the next authorized snapshot.
const watchers = new Set<(absolute: string) => void>();
export function noteUnlink(path: WatchPath) {
  if (!watchers.size) return;
  const absolute = absoluteKey(path);
  for (const note of watchers) note(absolute);
}
const interval = 150;
const maxWatchers = 16;
const maxPending = 256;

// Closing stops delivery immediately. Node keeps referenced handles visible
// through the close listener until the event loop processes the close.
const closing = {};
function releaseResources(watcher: FSWatcher) {
  const count = watchResources.get(watcher);
  if (!count) return;
  watchResources.delete(watcher);
  const pending = watchResources.get(closing) ?? 0;
  watchResources.set(closing, pending + count);
  if (!pending) {
    let cleanup: ReturnType<typeof setImmediate>;
    try {
      cleanup = setImmediate(() => watchResources.delete(closing));
    } catch (error) {
      watchResources.delete(closing);
      if (error instanceof Error && "code" in error && error.code === "ENOBUFS") return;
      throw error;
    }
    watchTimers.add(cleanup);
    cleanup.unref();
  }
}

function validateSignal(signal: unknown) {
  if (signal !== undefined && !(signal instanceof AbortSignal)) {
    throw Object.assign(new TypeError(`The "options.signal" property must be an instance of AbortSignal. Received ${received(signal)}`), {
      code: "ERR_INVALID_ARG_TYPE",
    });
  }
}

class WatchScope {
  #resource: InstanceType<typeof AsyncResource> | undefined;
  #depth = 0;
  #ending = false;

  init(type: "FSEVENTWRAP" | "STATWATCHER") {
    const resource = new AsyncResource(type);
    if (this.#ending) resource.emitDestroy();
    else this.#resource = resource;
  }
  #destroy() {
    const resource = this.#resource;
    this.#resource = undefined;
    resource?.emitDestroy();
  }
  hold(fn: () => void) {
    this.#depth++;
    try { fn(); }
    finally {
      if (--this.#depth === 0 && this.#ending) this.#destroy();
    }
  }
  run(fn: () => void) {
    const resource = this.#resource;
    if (!resource) return fn();
    this.hold(() => resource.runInAsyncScope(fn, undefined));
  }
  end() {
    if (this.#ending) return;
    this.#ending = true;
    if (this.#depth === 0) this.#destroy();
  }
}

export class FSWatcher extends EventEmitter {
  #closed = false;
  readonly #scope = new WatchScope();
  #prefix: string;
  #unlinked = new Set<string>();
  readonly #note = (path: string) => {
    if (!path.startsWith(this.#prefix) || this.#unlinked.size >= maxPending) return;
    const name = path.slice(this.#prefix.length);
    if (name && (this.#args[1] || !name.includes("/"))) this.#unlinked.add(name);
  };
  #args: [WatchPath, boolean];
  #previous: Map<string, Entry>;
  #ignore: (name:string)=>boolean;
  #removeAbort: (() => void) | undefined;
  readonly #encoding: string | undefined;
  #timer: ReturnType<typeof setTimeout> | undefined;
  #referenced: boolean;

  constructor(path: WatchPath, options: Options, listener?: Listener) {
    super();
    const {signal,encoding,recursive,throwIfNoEntry,ignore,persistent} = options;
    validateSignal(signal);
    if (watchers.size >= maxWatchers) throw Object.assign(Error("watcher limit"), {code: "EMFILE"});
    if (encoding && encoding !== "buffer" && !Buffer.isEncoding(encoding)) {
      throw Object.assign(new TypeError("Unknown encoding"), {code: "ERR_INVALID_ARG_VALUE"});
    }
    if (recursive !== undefined && typeof recursive !== "boolean") {
      throw Object.assign(new TypeError('The "options.recursive" property must be of type boolean. Received '+received(recursive)),{code:"ERR_INVALID_ARG_TYPE"});
    }
    if (recursive && throwIfNoEntry !== undefined && typeof throwIfNoEntry !== "boolean") {
      throw Object.assign(new TypeError('The "options.throwIfNoEntry" property must be of type boolean. Received '+received(throwIfNoEntry)),{code:"ERR_INVALID_ARG_TYPE"});
    }

    this.#ignore=makeIgnore(ignore);
    this.#prefix = absoluteKey(path).replace(/\/?$/, "/");
    this.#encoding = encoding;
    this.#args = [path, !!recursive];
    this.#referenced = persistent !== false;
    if (listener) this.on("change", listener);
    let snapshot: Snapshot;
    try {
      snapshot = taskSync("fs.watchSnapshot", this.#args) as Snapshot;
    } catch (error) {
      if (error instanceof Error && "code" in error && error.code === "ENOENT") {
        if (throwIfNoEntry === false) {
          this.#previous = new Map();
          this.#closed = !recursive;
          if (!this.#closed && signal) this.#attachAbort(signal);
          return;
        }
        const syscall = recursive ? "stat" : "watch";
        const filename = typeof path === "string" ? (recursive ? resolve("/",path) : path) :
          Buffer.from(recursive ? absoluteKey(path) : byteName(path),"latin1");
        throw Object.assign(new Error(`ENOENT: no such file or directory, ${syscall} '${filename}'`), {
          code: "ENOENT",
          errno: -2,
          syscall,
          path: filename,
          filename,
        });
      }
      throw error;
    }
    this.#previous = snapshotMap(snapshot);
    // Option getters can re-enter watch(). Reserve before running init hooks.
    if (watchers.size >= maxWatchers) throw Object.assign(Error("watcher limit"), {code: "EMFILE"});
    watchers.add(this.#note);
    try {
      this.#scope.init("FSEVENTWRAP");
      this.#setResources();
      if (!signal || this.#attachAbort(signal)) this.#schedule();
    } catch (error) {
      // A failed constructor has no close event or deferred resource count.
      watchResources.delete(this);
      try { this.#dispose(); }
      catch { /* Preserve the constructor error if a custom remover throws. */ }
      finally { this.#scope.end(); }
      throw error;
    }
  }
  #attachAbort(signal: AbortSignal) {
    if (signal.aborted) {
      process.nextTick(() => this.close());
      return false;
    }
    // An override may abort before calling the real addEventListener, or
    // call the listener and then throw. Publish close only after registration
    // succeeds, when the disposer exists and the caller can observe the event.
    let requested = false;
    let close: (() => void) | undefined;
    const remove = watchAbort(signal, () => {
      if (close) close();
      else requested = true;
    });
    this.#removeAbort = () => {
      close = undefined;
      remove();
    };
    try {
      const aborted = signal.aborted;
      if (this.#closed) {
        this.#detachAbort();
        return false;
      }
      if (aborted || requested) {
        process.nextTick(() => this.close());
        return false;
      }
      close = () => this.close();
      return true;
    } catch (error) {
      try { this.#detachAbort(); } catch { /* Preserve the registration error. */ }
      throw error;
    }
  }
  #detachAbort() {
    const remove = this.#removeAbort;
    this.#removeAbort = undefined;
    remove?.();
  }
  #setResources() {
    if (this.#closed || !this.#referenced || !watchers.has(this.#note)) {
      watchResources.delete(this);
      return;
    }
    // One logical subscription for the root, plus recursive directory and link targets.
    let count = 1;
    if (this.#args[1]) {
      for (const entry of this.#previous.values()) {
        if (entry.directory || entry.symlink) count++;
      }
    }
    watchResources.set(this, count);
  }
  #schedule() {
    if (this.#closed) return;
    const timer = setTimeout(() => {
      finishRequest(taskAsync("fs.watchSnapshot", this.#args),
        snapshot => this.#diff(snapshotMap(snapshot as Snapshot)),
        error => {
          if (this.#closed) return;
          if ((error as NodeJS.ErrnoException)?.code === "ENOENT") this.#diff(new Map(), true);
          else this.#fail(error);
        },
      );
    }, interval);
    if (this.#closed) {
      clearTimeout(timer);
      return;
    }
    this.#timer = timer;
    watchTimers.add(this.#timer);
    if (!this.#referenced) this.#timer.unref();
  }
  #fail(error: unknown) {
    if (this.#closed) return;
    this.#scope.hold(() => {
      try {
        try {
          if (this.#args[1]) this.close();
          else this.#dispose();
        } finally { this.#scope.run(() => this.emit("error", error)); }
      } finally { this.#scope.end(); }
    });
  }
  #diff(current: Map<string, Entry>, removed = false) {
    if (this.#closed) return;
    this.#scope.hold(() => {
      try { this.#deliver(current, removed); }
      finally {
        // A change listener can throw or close the watcher. If it remains
        // subscribed, advance the snapshot and keep exactly one poll alive.
        if (!this.#closed) {
          this.#previous = current;
          this.#setResources();
          if (removed) this.close();
          else {
            try { this.#schedule(); }
            catch (error) { this.#fail(error); }
          }
        }
      }
    });
  }
  #deliver(current: Map<string, Entry>, removed: boolean) {
    const unlinked = this.#unlinked;
    this.#unlinked = new Set();
    const recursive = this.#args[1];
    const rootRemoved = recursive && removed;
    const names = rootRemoved ? new Set([""]) : new Set(current.keys());
    if (!rootRemoved) {
      for (const name of this.#previous.keys()) names.add(name);
      for (const name of unlinked) names.add(name);
    }
    for (const name of names) {
      const before = this.#previous.get(name), after = current.get(name);
      let rename = true;
      if (before && after && !unlinked.has(name)) {
        if (recursive && before.directory && after.directory && sameFile(before,after)) continue;
        if (recursive && before.symlink && after.symlink) {
          if (unchanged(before, after) && unchanged(before.target, after.target)) continue;
        } else {
          if (unchanged(before, after)) continue;
          rename = !sameFile(before,after) && !(recursive && before.file && after.file);
        }
      }
      const bytes = Buffer.from(name,"latin1");
      const decoded = bytes.toString();
      try {
        const ignored = this.#ignore(decoded);
        if (this.#closed) return;
        if (ignored) continue;
      } catch (error) {
        try { this.close(); }
        finally { this.#scope.run(() => this.emit("error", error)); }
        return;
      }
      if (this.#closed) return;
      const encoding = this.#encoding;
      const filename = !encoding || encoding === "utf8" ? decoded :
        encoding === "buffer" ? bytes : bytes.toString(encoding as BufferEncoding);
      this.#scope.run(() => this.emit("change", rename ? "rename" : "change", filename));
      if (this.#closed) return;
    }
  }
  ref() { this.#referenced = true; this.#setResources(); this.#timer?.ref(); return this; }
  unref() { this.#referenced = false; watchResources.delete(this); this.#timer?.unref(); return this; }

  #dispose() {
    this.#closed = true;
    watchers.delete(this.#note);
    try { releaseResources(this); }
    finally {
      this.#unlinked.clear();
      this.#previous.clear();
      const timer = this.#timer;
      this.#timer = undefined;
      try { if (timer) clearTimeout(timer); }
      finally { this.#detachAbort(); }
    }
  }
  close() {
    if (this.#closed) return;
    const notify = () => {
      try { this.#scope.run(() => this.emit("close")); }
      finally { this.#scope.end(); }
    };
    // A custom abort remover may throw after all host resources are
    // detached. Pending promises.watch() consumers still need a wake-up.
    try { this.#dispose(); }
    finally {
      if (this.#args[1]) notify();
      else {
        try { process.nextTick(notify); }
        catch (error) {
          this.#scope.end();
          throw error;
        }
      }
    }
  }
}

export function watch(path: WatchPath, options: Options | Listener | string = {}, listener?: Listener) {
  if (typeof options === "function") return new FSWatcher(path, {}, options);
  return new FSWatcher(path, typeof options === "string" ? {encoding: options} : options, listener);
}

type ChangeOptions = Options & {maxQueue?:number, overflow?:"ignore"|"error"};
export async function* changes(resolvePath: () => WatchPath, options: ChangeOptions = {}) {
  const path=resolvePath();
  if (options === null || typeof options !== "object" || Array.isArray(options)) {
    throw Object.assign(new TypeError(`The "options" argument must be of type object. Received ${received(options)}`), {
      code: "ERR_INVALID_ARG_TYPE",
    });
  }
  const {persistent = true, recursive = false, encoding = "utf8", maxQueue = maxPending,
    overflow = "ignore", signal, ignore} = options;
  for (const [name, value] of [["persistent", persistent], ["recursive", recursive]] as const) {
    if (typeof value !== "boolean") {
      throw Object.assign(new TypeError(`The "options.${name}" property must be of type boolean. Received ${received(value)}`), {
        code: "ERR_INVALID_ARG_TYPE",
      });
    }
  }
  if (typeof maxQueue !== "number") {
    throw Object.assign(new TypeError('The "options.maxQueue" property must be of type number. Received '+received(maxQueue)),{code:"ERR_INVALID_ARG_TYPE"});
  }
  if (!Number.isSafeInteger(maxQueue)) {
    throw Object.assign(new RangeError('The value of "options.maxQueue" is out of range. Received '+maxQueue),{code:"ERR_OUT_OF_RANGE"});
  }
  if (overflow !== "error" && overflow !== "ignore") {
    throw Object.assign(new TypeError(`The "options.overflow" property must be "error" or "ignore". Received ${received(overflow)}`), {
      code: "ERR_INVALID_ARG_VALUE",
    });
  }
  validateSignal(signal);
  if (typeof encoding !== "string") {
    throw Object.assign(new TypeError(`The "options.encoding" property must be of type string. Received ${received(encoding)}`), {
      code: "ERR_INVALID_ARG_VALUE",
    });
  }
  const bound = Math.min(maxQueue, maxPending);
  const abortError=()=>Object.assign(new Error("The operation was aborted",{cause:signal?.reason}),{name:"AbortError",code:"ABORT_ERR"});
  if (signal?.aborted) throw abortError();
  const queue: Change[] = [];
  let finished = false;
  let failed: {error: unknown} | undefined;
  let wake: (() => void) | undefined;
  const watcher = new FSWatcher(path, {
    persistent, recursive, encoding, ignore, ...(signal === undefined ? {} : {signal}), throwIfNoEntry:true,
  }, (eventType, filename) => {
    // User limits may lower the queue bound, never increase the host cap.
    if (queue.length >= bound && overflow !== "error") {
      process.emitWarning("fs.watch maxQueue exceeded", "Warning");
      return;
    }
    if (queue.length >= bound) {
      queue.length = 0;
      failed = {error: Object.assign(Error("watch queue limit"), {code: "ERR_FS_WATCH_QUEUE_OVERFLOW"})};
      watcher.close();
    } else queue.push({eventType, filename});
    wake?.();
  });
  watcher.once("error", error => { failed = {error}; wake?.(); });
  watcher.once("close", () => { finished = true; wake?.(); });
  try {
    for (;;) {
      const change=queue.shift();
      if (change) {
        yield change;
        continue;
      }
      if (failed) throw failed.error;
      if (signal?.aborted) throw abortError();
      if (finished) return;
      await new Promise<void>(resolve=>{wake=resolve});
    }
  } finally {
    watcher.close();
  }
}

type FileStat = import("node:fs").Stats | import("node:fs").BigIntStats;
type StatListener = (current: FileStat, previous: FileStat) => void;
type WatchOptions = {interval?: number; persistent?: boolean; bigint?: boolean};
type StatProvider = {
  statSync(path: WatchPath,options: {throwIfNoEntry:false; bigint:boolean}): FileStat | undefined;
  promises: {stat(path: WatchPath, options: {bigint:boolean}): Promise<FileStat>};
};
export function polling(fs: StatProvider, missing: (bigint:boolean) => FileStat) {
  const files = new Map<string,StatWatcher>();
  const adjustRefs = Symbol("adjustRefs");
  let initialize: (watcher: StatWatcher, listener: StatListener) => void;
  class StatWatcher extends EventEmitter {
    static { initialize = (watcher, listener) => watcher.#initialize(listener); }
    readonly #scope = new WatchScope();
    #timer: ReturnType<typeof setTimeout> | undefined;
    #previous: FileStat | undefined;
    #closed = false;
    #referenced: boolean;
    // Adding a listener increments both counters without re-ref'ing an
    // unreferenced handle. Carry the actual timer state across poll cycles.
    #refCount = 1;
    #maxRefCount = 1;
    readonly #path: WatchPath;
    readonly #key: string;
    readonly #interval: number;
    readonly #bigint: boolean;
    constructor(path: WatchPath, key: string, options: WatchOptions) {
      super();
      // A binary provider marker already holds its original byte sequence.
      // Root-relative strings need a leading slash before later stat calls.
      this.#path = typeof path === "string" && path && !path.startsWith("/") ? "/" + path : path;
      this.#key = key;
      this.#interval = Math.max(1,options.interval ?? 5007);
      this.#bigint = !!options.bigint;
      this.#referenced = !!options.persistent;
      if (!this.#referenced) this.#refCount = 0;
    }
    #initialize(listener: StatListener) {
      try {
        this.on("change",listener);
        this.#previous = fs.statSync(this.#path,{throwIfNoEntry:false,bigint:this.#bigint});
        if (this.#closed) return;
        this.#scope.init("STATWATCHER");
        if (this.#closed) return;
        if (!this.#previous) process.nextTick(() => {
          if (!this.#closed) this.#scope.run(() => this.emit("change",this.#copy(),this.#copy()));
        });
        this.#schedule();
      } catch (error) {
        if (files.get(this.#key) === this) files.delete(this.#key);
        if (this.#closed) throw error;
        this.#closed = true;
        try { if (this.#timer) clearTimeout(this.#timer); }
        finally { this.#scope.end(); }
        throw error;
      }
    }
    #copy(stat?: FileStat) {
      const original = stat ?? missing(this.#bigint);
      // Preserve the non-enumerable file type flags without allowing a
      // listener to mutate the snapshot used for the next comparison.
      return Object.create(Object.getPrototypeOf(original),Object.getOwnPropertyDescriptors(original)) as FileStat;
    }
    #schedule() {
      if (this.#closed) return;
      const timer = setTimeout(() => {
        try {
          finishRequest(fs.promises.stat(this.#path,{bigint:this.#bigint}),value=>this.#update(value),error=>{
            if (this.#closed) return;
            const code = (error as NodeJS.ErrnoException)?.code;
            if (code === "ENOENT" || code === "ENOTDIR") this.#update(undefined);
            else this.#fail(error);
          });
        } catch (error) { this.#fail(error); }
      },this.#interval);
      if (this.#closed) {
        clearTimeout(timer);
        return;
      }
      this.#timer = timer;
      if (!this.#referenced) this.#timer.unref();
    }
    #fail(error: unknown) {
      if (this.#closed) return;
      this.stop();
      this.#scope.run(() => this.emit("error",error));
    }
    #update(next: FileStat | undefined) {
      if (this.#closed) return;
      const prev = this.#previous;
      this.#previous = next;
      const modified = next && prev && "mtimeNs" in next && "mtimeNs" in prev
        ? next.mtimeNs !== prev.mtimeNs || next.ctimeNs !== prev.ctimeNs
        : next?.mtimeMs !== prev?.mtimeMs || next?.ctimeMs !== prev?.ctimeMs;
      try {
        if (next?.dev !== prev?.dev || next?.ino !== prev?.ino || next?.size !== prev?.size || modified ||
            next?.uid !== prev?.uid || next?.gid !== prev?.gid ||
            next?.mode !== prev?.mode || next?.nlink !== prev?.nlink)
          this.#scope.run(() => this.emit("change",this.#copy(next),this.#copy(prev)));
      } finally {
        try { this.#schedule(); }
        catch (error) { this.#fail(error); }
      }
    }
    [adjustRefs](operation: "add" | "clean", remaining = 0) {
      if (operation === "add") {
        this.#refCount++;
        this.#maxRefCount++;
      } else if (remaining < this.#maxRefCount) {
        // Nested unwatchFile calls may already have accounted for some
        // removals. Only consume references still exceeding the new count.
        const removed = this.#maxRefCount - remaining;
        this.#maxRefCount = remaining;
        this.#refCount = Math.max(0,this.#refCount - removed);
        if (!this.#refCount) {
          this.#referenced = false;
          this.#timer?.unref();
        }
      }
    }
    ref() {
      if (this.#closed || this.#refCount === this.#maxRefCount) return this;
      if (this.#refCount++ === 0) {
        this.#referenced = true;
        this.#timer?.ref();
      }
      return this;
    }
    unref() {
      if (this.#closed || this.#refCount === 0) return this;
      if (--this.#refCount === 0) {
        this.#referenced = false;
        this.#timer?.unref();
      }
      return this;
    }
    stop() {
      if (this.#closed) return;
      this.#closed = true;
      if (files.get(this.#key) === this) files.delete(this.#key);
      const notify = () => {
        try { this.#scope.run(() => this.emit("stop")); }
        finally { this.#scope.end(); }
      };
      const timer = this.#timer;
      this.#timer = undefined;
      try {
        if (timer) clearTimeout(timer);
        process.nextTick(notify);
      } catch (error) {
        this.#scope.end();
        throw error;
      }
    }
  }
  function watchFile(file: WatchPath, options: WatchOptions | StatListener = {}, listener?: StatListener) {
    if (typeof options === "function") {listener=options; options={};}
    if (typeof listener !== "function" || !options || typeof options !== "object")
      throw Object.assign(new TypeError("Expected a change listener and options"),{code:"ERR_INVALID_ARG_TYPE"});
    const key = absoluteKey(file);
    const settings = {interval:5007, persistent:true, ...options};
    let watcher = files.get(key);
    if (!watcher) {
      if (files.size >= maxWatchers) throw Object.assign(Error("Watcher limit"),{code:"EMFILE"});
      const {interval} = settings;
      if (typeof interval !== "number")
        throw Object.assign(new TypeError("Expected a numeric polling interval"),{code:"ERR_INVALID_ARG_TYPE"});
      if (!Number.isInteger(interval) || interval < 0 || interval > 0x7fffffff)
        throw Object.assign(new RangeError("Invalid polling interval"),{code:"ERR_OUT_OF_RANGE"});
      // An init hook can watch or unwatch the same path. Reserve one slot
      // first so nested callers share this watcher and cannot orphan a timer.
      watcher = new StatWatcher(file,key,settings);
      files.set(key,watcher);
      initialize(watcher,listener);
      return watcher;
    }
    // A newListener hook can throw before the listener is registered.
    watcher.on("change",listener);
    watcher[adjustRefs]("add");
    return watcher;
  }
  function unwatchFile(file: WatchPath, listener?: StatListener) {
    const watcher = files.get(absoluteKey(file));
    if (!watcher) return;
    try {
      if (typeof listener === "function") watcher.removeListener("change",listener);
      else watcher.removeAllListeners("change");
    } finally {
      // removeListener hooks run after deletion, including a partial
      // removeAllListeners. Never strand an empty watcher in the map.
      const after = watcher.listenerCount("change");
      watcher[adjustRefs]("clean",after);
      if (!after) watcher.stop();
    }
  }
  return {watchFile,unwatchFile};
}
