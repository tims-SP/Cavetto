// Spec: docs/specs/node-compat.md
import {DomError} from "./dom-exception";
import {hasTransferSignals,requireTransfer} from "./signal-transfer.ts";
const noTransfer=new WeakSet<object>();
const noClone=new WeakSet<object>();
let marked=false;
function object(value:unknown):value is object {
  return !!value && (typeof value==="object" || typeof value==="function");
}
export function markAsUntransferable(value:unknown) {
  if(object(value)) noTransfer.add(value);
}
export function isMarkedAsUntransferable(value:unknown) {
  return object(value) && noTransfer.has(value);
}
export function markAsUncloneable(value:unknown) {
  if(!object(value) || Array.isArray(value) || ArrayBuffer.isView(value) ||
     value instanceof ArrayBuffer || value instanceof Date || value instanceof RegExp ||
     value instanceof Map || value instanceof Set ||
     (typeof SharedArrayBuffer==="function" && value instanceof SharedArrayBuffer)) return;
  marked=true;
  noClone.add(value);
}
export function checkTransfer(list:readonly unknown[]) {
  for(const item of list) if(isMarkedAsUntransferable(item) || DomError.branded(item))
    throw new DomError("Object cannot be transferred","DataCloneError");
}
export function checkClone(value:unknown) {
  if(marked && object(value) && noClone.has(value))
    throw new DomError("Object could not be cloned","DataCloneError");
}
// Inspect data properties without invoking user getters a second time.
export function checkGraph(value:unknown,signals?:Set<globalThis.AbortSignal>) {
  if((!marked && !hasTransferSignals()) || !object(value)) return;
  const pending:unknown[]=[value],seen=new Set<object>();
  while(pending.length) {
    const item=pending.pop();
    if(!object(item) || seen.has(item)) continue;
    seen.add(item);
    checkClone(item);
    requireTransfer(item,signals);
    if(ArrayBuffer.isView(item) || item instanceof ArrayBuffer) continue;
    if(item instanceof Set) Set.prototype.forEach.call(item,(v:unknown)=>pending.push(v));
    else if(item instanceof Map) Map.prototype.forEach.call(item,(v:unknown,k:unknown)=>pending.push(k,v));
    else for(const key of Object.keys(item)) {
      const d=Object.getOwnPropertyDescriptor(item,key);
      if(d && "value" in d && object(d.value)) pending.push(d.value);
    }
  }
}
