// Spec: docs/specs/node-compat.md
import {DomError} from "./dom-exception";
import {hasTransferSignals,prepareSignals,requireTransfer} from "./signal-transfer.ts";
const mapForEach=Map.prototype.forEach, setForEach=Set.prototype.forEach;
const descriptor=Object.getOwnPropertyDescriptor, hasOwn=Object.hasOwn;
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
// Inspect own data properties without invoking source getters. Branded hosts
// can provide their own copy and stop the walk at the private-state boundary.
export function checkGraph(
  value:unknown, signals?:Set<globalThis.AbortSignal>, visit?:(item:object)=>boolean,
) {
  if((!visit && !marked && !hasTransferSignals()) || !object(value)) return;
  const pending:object[]=[value],seen=new Set<object>();
  function enqueue(item:unknown) {
    if(object(item)) pending.push(item);
  }
  function property(item:object,key:string) {
    const d=descriptor(item,key);
    if(d && hasOwn(d,"value")) enqueue(d.value);
  }
  if(signals && hasTransferSignals()) prepareSignals(signals,enqueue);
  while(pending.length) {
    const item=pending.pop()!;
    if(seen.has(item)) continue;
    seen.add(item);
    checkClone(item);
    requireTransfer(item,signals);
    // Error.cause is serialized even when non-enumerable, including on a
    // branded DOMException that otherwise stops the graph walk.
    if(item instanceof Error) property(item,"cause");
    if(visit?.(item) || ArrayBuffer.isView(item) || item instanceof ArrayBuffer) continue;
    if(item instanceof Set) setForEach.call(item,enqueue);
    else if(item instanceof Map) mapForEach.call(item,(v:unknown,k:unknown)=>{
      enqueue(k);
      enqueue(v);
    });
    else for(const key of Object.keys(item)) property(item,key);
  }
}
