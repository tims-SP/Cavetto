// Spec: docs/specs/node-compat.md
import {AbortController,AbortSignal,resistantOption,type ResistantOptions} from "./abort.ts";
import {DomError} from "./dom-exception.ts";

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
    if (done || !source.aborted) return;
    done = true;
    source.removeEventListener("abort",listener);
    watches?.unregister(target);
    const receiver = target.deref();
    if (!receiver) return;
    const reason = structuredClone(source.reason);
    setImmediate(()=>receiver.abort(reason));
  }
  const options: ResistantOptions = {[resistantOption]:true};
  source.addEventListener("abort",listener,options);
  watches?.register(target.deref()!,{signal:new WeakRef(source),listener},target);
}
function mirror(source:globalThis.AbortSignal) {
  const dest = transferableAbortController();
  if (source.aborted) dest.abort(structuredClone(source.reason));
  else follow(source,new WeakRef(dest));
  return dest.signal;
}

// Cloning the envelope in one native call preserves cycles and aliases.
// The cloned signal shells have no private state. Use their identities to
// replace only those objects, without invoking input accessors a second time.
export function cloneWithSignals<T>(clone:typeof structuredClone,value:T,signals:Set<globalThis.AbortSignal>):T {
  if (isTransferSignal(value)) return mirror(value) as T;
  const sources = [...signals];
  const [result,shells] = clone([value,sources] as const);
  const replacements = new Map<object,object>();
  for (let i=0; i<shells.length; i++) replacements.set(shells[i]!,mirror(sources[i]!));
  const seen = new Set<object>();
  const pending:object[] = [];
  function replace(item:unknown):unknown {
    if (!item || typeof item !== "object") return item;
    if (replacements.has(item)) return replacements.get(item);
    if (!seen.has(item) && !ArrayBuffer.isView(item) && !(item instanceof ArrayBuffer)) {
      seen.add(item);
      pending.push(item);
    }
    return item;
  }
  const root = replace(result);
  while (pending.length) {
    const obj = pending.pop()!;
    if (obj instanceof Map) {
      const entries = [...obj];
      obj.clear();
      for (const [k,v] of entries) obj.set(replace(k),replace(v));
    } else if (obj instanceof Set) {
      const entries = [...obj];
      obj.clear();
      for (const item of entries) obj.add(replace(item));
    } else {
      for (const key of Object.keys(obj)) {
        const current:unknown = Reflect.get(obj,key);
        const next = replace(current);
        if (current !== next) Reflect.set(obj,key,next);
      }
    }
  }
  return root as T;
}
export function requireTransfer(item:object, signals?:Set<globalThis.AbortSignal>) {
  if (isTransferSignal(item) && !signals?.has(item))
    throw new DomError("Object that needs transfer was found in message but not listed in transferList","DataCloneError");
}
