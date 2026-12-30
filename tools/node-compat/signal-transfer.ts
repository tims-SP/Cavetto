// Spec: docs/specs/node-compat.md
import {AbortController,AbortSignal,resistantOption,signalAborted,type ResistantOptions} from "./abort.ts";
import {projectHosts} from "./clone-projection.ts";
import {DomError} from "./dom-exception.ts";
import {scheduleMessage} from "./message-events.ts";

const mapForEach = Map.prototype.forEach, mapGet = Map.prototype.get;
const mapSet = Map.prototype.set, mapClear = Map.prototype.clear;
const setForEach = Set.prototype.forEach, setHas = Set.prototype.has;
const setAdd = Set.prototype.add, setClear = Set.prototype.clear;
const descriptor = Object.getOwnPropertyDescriptor, define = Object.defineProperty;
const hasOwn = Object.hasOwn, ownKeys = Object.keys, remove = Reflect.deleteProperty;
const aborted = function(this:globalThis.AbortSignal) {return signalAborted(this);};
const defer = globalThis.setImmediate, clear = globalThis.clearImmediate;
const transferable = new WeakSet<object>();
let active = false;
export function transferableAbortSignal(signal:globalThis.AbortSignal) {
  if (!(signal instanceof AbortSignal)) {
    throw Object.assign(new TypeError('The "signal" argument must be an instance of AbortSignal.'), {code:"ERR_INVALID_ARG_TYPE"});
  }
  transferable.add(signal);
  active = true;
  return signal;
}
export function transferableAbortController() {
  const controller = new AbortController();
  transferableAbortSignal(controller.signal as unknown as globalThis.AbortSignal);
  return controller;
}
export function isTransferSignal(value:unknown): value is globalThis.AbortSignal {
  return !!value && typeof value==="object" && transferable.has(value);
}
export function hasTransferSignals() {return active;}

type Watch = {signal:WeakRef<globalThis.AbortSignal>, listener:WeakRef<()=>void>};
const watches = typeof FinalizationRegistry === "function" ?
  new FinalizationRegistry<Watch>(({signal,listener})=>{
    const callback=listener.deref();
    if (callback) signal.deref()?.removeEventListener("abort",callback);
  }) : undefined;

function follow(source:globalThis.AbortSignal, target:WeakRef<AbortController>) {
  let installing = true, detached = false;
  let wake:ReturnType<typeof setImmediate>|undefined;
  let pending:{receiver:AbortController; reason:unknown}|undefined;
  function deliver() {
    wake = undefined;
    const entry = pending;
    pending = undefined;
    entry?.receiver.abort(entry.reason);
  }
  function detach() {
    if (detached) return;
    detached = true;
    watches?.unregister(target);
    source.removeEventListener("abort",listener);
  }
  function cancel() {
    pending = undefined;
    if (wake !== undefined) clear(wake);
    detach();
  }
  function listener() {
    // Synthetic notifications do not consume the real abort. An override
    // can abort during registration, before attaching this callback.
    if (installing || detached || !aborted.call(source)) return;
    try { detach(); }
    finally {
      const receiver = target.deref();
      if (receiver) {
        // Like a port send, an uncloneable late reason fails at the source.
        pending = {receiver,reason:structuredClone(source.reason)};
        wake = scheduleMessage(deliver,defer);
      }
    }
  }
  const options: ResistantOptions = {[resistantOption]:true};
  try {
    source.addEventListener("abort",listener,options);
    watches?.register(target.deref()!,{signal:new WeakRef(source),listener:new WeakRef(listener)},target);
    installing = false;
    if (aborted.call(source)) listener();
    return cancel;
  } catch (error) {
    try { cancel(); } catch { /* Preserve the registration failure. */ }
    throw error;
  }
}

type Signal = globalThis.AbortSignal;
type Snapshot = {sources:Signal[]; reasons:({value:unknown} | null)[]; nativeErrors?:boolean};
const prepared = new WeakMap<Set<Signal>,Snapshot>();

// Reasons already present at transfer participate in the same clone graph.
// Keep their identities from validation through serialization, including
// cycles back to the signal, without re-reading a reason getter.
export function prepareSignals(signals:Set<Signal>, enqueue:(item:unknown)=>void) {
  const snapshot:Snapshot = {sources:[],reasons:[]};
  setForEach.call(signals,(source:Signal)=>{
    snapshot.sources.push(source);
    if (aborted.call(source)) {
      const value:unknown = source.reason;
      snapshot.reasons.push({value});
      enqueue(value);
    } else {
      // A message getter can abort its signal during serialization. Inspect
      // the real flag at the end of the same envelope, after the message,
      // so a reason pointing into that message reuses its clone.
      const pending = {__proto__:null,enumerable:true,
        get:()=>aborted.call(source) ? {value:source.reason} : null,
      };
      define(snapshot.reasons,snapshot.reasons.length,pending);
    }
  });
  prepared.set(signals,snapshot);
  return snapshot;
}

// One engine operation preserves aliasing between message data, host shells,
// map keys, non-enumerable causes and the reasons of transferred signals.
export function cloneWithHosts<T>(
  clone:typeof structuredClone, value:T, signals:Set<Signal>, copies:Map<object,object>,
  commit:(result:T)=>T, used:Set<object> = new Set(),
):T {
  const {sources,reasons,nativeErrors} = prepared.get(signals) ?? prepareSignals(signals,()=>{});
  prepared.delete(signals);
  const hosts:object[] = [], targets:object[] = [];
  mapForEach.call(copies,(copy:object,source:object)=>{
    hosts.push(source);
    targets.push(copy);
  });
  const projection = nativeErrors ? undefined : projectHosts(hosts,sources);
  const graph = {value,sources,hosts,reasons};
  const {packet,missing,tag} = clone({
    packet:projection ? projection.project(graph) as typeof graph : graph,
    missing:projection?.missing,
    tag:projection?.tag,
  });
  const replacements = new Map<object,object>();
  for (let i=0; i<hosts.length; i++) mapSet.call(replacements,packet.hosts[i]!,targets[i]!);
  const controllers:AbortController[] = [];
  const records = new Map<object,{value:unknown}>();
  for (let i=0; i<sources.length; i++) {
    const controller = transferableAbortController();
    controllers.push(controller);
    const shell = packet.sources[i]!;
    mapSet.call(replacements,shell,controller.signal);
    if (packet.reasons[i]) mapSet.call(records,shell,packet.reasons[i]!);
  }

  const seen = new Set<object>();
  const pending:object[] = [];
  function replace(item:unknown):unknown {
    if (!item || typeof item !== "object") return item;
    const copy:unknown = mapGet.call(replacements,item);
    if (copy !== undefined) {
      // Follow host-only edges only when reached from the message.
      // An unused transfer-list signal must not retain a listener or a
      // port reachable solely through its reason.
      if (!setHas.call(used,copy)) {
        setAdd.call(used,copy);
        pending.push(item);
      }
      return copy;
    }
    if (!setHas.call(seen,item) && !ArrayBuffer.isView(item) && !(item instanceof ArrayBuffer)) {
      setAdd.call(seen,item);
      pending.push(item);
    }
    return item;
  }
  function replaceEntry(value:unknown) {
    if (tag && value && typeof value === "object" && descriptor(value,"tag")?.value === tag) {
      return replace(descriptor(value,"value")?.value);
    }
    return replace(value);
  }
  const root = replace(packet.value);
  while (pending.length) {
    const obj = pending.pop()!;
    const host = mapGet.call(replacements,obj);
    if (host !== undefined) {
      const record = mapGet.call(records,obj);
      if (record) record.value = replace(record.value);
      if (host instanceof Error) {
        const cause = descriptor(obj,"cause");
        if (cause && hasOwn(cause,"value") && (!missing || cause.value !== missing)) {
          define(host,"cause",{value:replace(cause.value),writable:true,configurable:true});
        }
      }
      continue;
    }
    if (obj instanceof Map) {
      const entries:{key:unknown; value:unknown}[] = [];
      mapForEach.call(obj,(v:unknown,k:unknown)=>entries.push({key:replaceEntry(k),value:replaceEntry(v)}));
      mapClear.call(obj);
      for (let i=0; i<entries.length; i++) {
        const entry = entries[i]!;
        mapSet.call(obj,entry.key,entry.value);
      }
    } else if (obj instanceof Set) {
      const entries:unknown[] = [];
      setForEach.call(obj,(item:unknown)=>entries.push(replaceEntry(item)));
      setClear.call(obj);
      for (let i=0; i<entries.length; i++) setAdd.call(obj,entries[i]);
    } else {
      const keys = ownKeys(obj);
      if (obj instanceof Error) {
        const cause = descriptor(obj,"cause");
        if (cause && !cause.enumerable) keys.push("cause");
        if (obj instanceof AggregateError && !descriptor(obj,"errors")?.enumerable) keys.push("errors");
      }
      for (let i=0; i<keys.length; i++) {
        const key = keys[i]!;
        const d = descriptor(obj,key);
        if (!d || !hasOwn(d,"value")) continue;
        if (missing && d.value === missing) {
          remove(obj,key);
          continue;
        }
        const next = replace(d.value);
        if (next !== d.value) define(obj,key,{value:next});
      }
    }
  }
  // A later subscription or a reentrant port/buffer validation can fail
  // after some followers are installed. Roll back the whole pending batch.
  const subscriptions:(()=>void)[] = [];
  try {
    for (let i=0; i<controllers.length; i++) {
      const controller = controllers[i]!;
      if (!setHas.call(used,controller.signal)) continue;
      const record = packet.reasons[i];
      if (record) controller.abort(record.value);
      else subscriptions.push(follow(sources[i]!,new WeakRef(controller)));
    }
    return commit(root as T);
  } catch (error) {
    for (let i=subscriptions.length-1; i>=0; i--) {
      try { subscriptions[i]!(); } catch { /* Continue rolling back the other signals. */ }
    }
    throw error;
  }
}
export function requireTransfer(item:object, signals?:Set<globalThis.AbortSignal>) {
  if (isTransferSignal(item) && (!signals || !setHas.call(signals,item)))
    throw new DomError("Object that needs transfer was found in message but not listed in transferList","DataCloneError");
}
