// Spec: docs/specs/node-compat.md
import {AbortController,AbortSignal,resistantOption,type ResistantOptions} from "./abort.ts";
import {DomError} from "./dom-exception.ts";

const mapForEach = Map.prototype.forEach, mapGet = Map.prototype.get;
const mapSet = Map.prototype.set, mapClear = Map.prototype.clear;
const setForEach = Set.prototype.forEach, setHas = Set.prototype.has;
const setAdd = Set.prototype.add, setClear = Set.prototype.clear;
const descriptor = Object.getOwnPropertyDescriptor, define = Object.defineProperty;
const hasOwn = Object.hasOwn, ownKeys = Object.keys;
const aborted = descriptor(AbortSignal.prototype,"aborted")!.get!;
const defer = globalThis.setImmediate;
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

type Watch = {signal:WeakRef<globalThis.AbortSignal>, listener:()=>void};
const watches = typeof FinalizationRegistry === "function" ?
  new FinalizationRegistry<Watch>(({signal,listener})=>signal.deref()?.removeEventListener("abort",listener)) : undefined;

function follow(source:globalThis.AbortSignal, target:WeakRef<AbortController>) {
  let done = false;
  function listener() {
    // dispatchEvent("abort") does not change the controller's state. Keep
    // listening until a real abort, even after a synthetic notification.
    if (done || !aborted.call(source)) return;
    done = true;
    source.removeEventListener("abort",listener);
    watches?.unregister(target);
    const receiver = target.deref();
    if (!receiver) return;
    const reason = structuredClone(source.reason);
    defer(()=>receiver.abort(reason));
  }
  const options: ResistantOptions = {[resistantOption]:true};
  source.addEventListener("abort",listener,options);
  if (done) return;
  watches?.register(target.deref()!,{signal:new WeakRef(source),listener},target);
  // Another signal's reason getter may have run after this record was read.
  if (aborted.call(source)) listener();
}

type Signal = globalThis.AbortSignal;
type Snapshot = {sources:Signal[]; reasons:({value:unknown} | null)[]};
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
      define(snapshot.reasons,snapshot.reasons.length,{
        enumerable:true,
        get:()=>aborted.call(source) ? {value:source.reason} : null,
      });
    }
  });
  prepared.set(signals,snapshot);
  return snapshot;
}

// One engine operation preserves aliasing between message data, host shells,
// map keys, non-enumerable causes and the reasons of transferred signals.
export function cloneWithHosts<T>(
  clone:typeof structuredClone, value:T, signals:Set<Signal>, copies:Map<object,object>,
):T {
  const {sources,reasons} = prepared.get(signals) ?? prepareSignals(signals,()=>{});
  prepared.delete(signals);
  const hosts:object[] = [], targets:object[] = [];
  const causes:{index:number; value:unknown}[] = [];
  mapForEach.call(copies,(copy:object,source:object)=>{
    if (source instanceof Error) {
      const d = descriptor(source,"cause");
      if (d && hasOwn(d,"value")) causes.push({index:hosts.length,value:d.value});
    }
    hosts.push(source);
    targets.push(copy);
  });
  const packet = clone([value,sources,hosts,causes,reasons] as const);
  const replacements = new Map<object,object>();
  for (let i=0; i<hosts.length; i++) mapSet.call(replacements,packet[2][i]!,targets[i]!);
  const controllers:AbortController[] = [];
  for (let i=0; i<sources.length; i++) {
    const controller = transferableAbortController();
    controllers.push(controller);
    mapSet.call(replacements,packet[1][i]!,controller.signal);
  }

  const seen = new Set<object>();
  const pending:object[] = [];
  function replace(item:unknown):unknown {
    if (!item || typeof item !== "object") return item;
    const copy:unknown = mapGet.call(replacements,item);
    if (copy !== undefined) return copy;
    if (!setHas.call(seen,item) && !ArrayBuffer.isView(item) && !(item instanceof ArrayBuffer)) {
      setAdd.call(seen,item);
      pending.push(item);
    }
    return item;
  }
  const root = replace(packet[0]);
  for (let i=0; i<packet[3].length; i++) {
    const {index,value:cause} = packet[3][i]!;
    define(targets[index]!,"cause",{value:replace(cause),writable:true,configurable:true});
  }
  for (let i=0; i<packet[4].length; i++) {
    const record = packet[4][i];
    if (record) record.value = replace(record.value);
  }
  while (pending.length) {
    const obj = pending.pop()!;
    if (obj instanceof Map) {
      const entries:{key:unknown; value:unknown}[] = [];
      mapForEach.call(obj,(v:unknown,k:unknown)=>entries.push({key:replace(k),value:replace(v)}));
      mapClear.call(obj);
      for (let i=0; i<entries.length; i++) {
        const entry = entries[i]!;
        mapSet.call(obj,entry.key,entry.value);
      }
    } else if (obj instanceof Set) {
      const entries:unknown[] = [];
      setForEach.call(obj,(item:unknown)=>entries.push(replace(item)));
      setClear.call(obj);
      for (let i=0; i<entries.length; i++) setAdd.call(obj,entries[i]);
    } else {
      const keys = ownKeys(obj);
      if (obj instanceof Error) {
        const cause = descriptor(obj,"cause");
        if (cause && !cause.enumerable) keys.push("cause");
      }
      for (let i=0; i<keys.length; i++) {
        const key = keys[i]!;
        const d = descriptor(obj,key);
        if (!d || !hasOwn(d,"value")) continue;
        const next = replace(d.value);
        if (next !== d.value) define(obj,key,{value:next});
      }
    }
  }
  // Serialization can fail. Subscribe only once the complete graph exists.
  for (let i=0; i<controllers.length; i++) {
    const controller = controllers[i]!;
    const record = packet[4][i];
    if (record) controller.abort(record.value);
    else follow(sources[i]!,new WeakRef(controller));
  }
  return root as T;
}
export function requireTransfer(item:object, signals?:Set<globalThis.AbortSignal>) {
  if (isTransferSignal(item) && (!signals || !setHas.call(signals,item)))
    throw new DomError("Object that needs transfer was found in message but not listed in transferList","DataCloneError");
}
