// Spec: docs/specs/node-compat.md
// Reject non-JSON data rather than silently dropping properties or converting NaNs.
import {DomError} from "./dom-exception";
import {requireTransfer} from "./signal-transfer.ts";
import {isWorkerKey} from "./worker-data.ts";
import {requireFileTransfer} from "./file-transfer.ts";
import {checkTransfer,checkClone} from "./clone-policy";
export function encodeMessage(value: unknown, transfer: readonly unknown[] = []): string {
  const fail = () => Object.assign(new TypeError("Worker messages require JSON-compatible data"), {
    name: "DataCloneError", code: "ERR_WORKER_UNSUPPORTED_DATA",
  });
  checkTransfer(transfer);
  if (transfer.length > 0) throw fail();
  const seen = new Set<object>();
  function visit(item: unknown, depth: number) {
    checkClone(item);
    if (depth > 64) throw fail();
    if (item === null || typeof item === "boolean" || typeof item === "string") return;
    if (typeof item === "number" && Number.isFinite(item)) return;
    if (typeof item !== "object" || seen.has(item)) throw fail();
    requireFileTransfer(item);
    if (!Array.isArray(item) && ![null, Object.prototype].includes(Object.getPrototypeOf(item))) throw fail();
    seen.add(item);
    for (const child of Object.values(item)) visit(child, depth + 1);
  }
  visit(value, 0);
  const text = JSON.stringify(value);
  if (text.length > 65536) throw fail();
  return text;
}

// Ordinary Worker ⇄ parentPort messages use SpiderMonkey's structured clone.
// The service and loader protocols above deliberately remain bounded JSON.
const nativeMap = Map;
const nativeSet = Set;
const mapSize = Object.getOwnPropertyDescriptor(Map.prototype,"size")!.get!;
const setSize = Object.getOwnPropertyDescriptor(Set.prototype,"size")!.get!;
const eachMap = Map.prototype.forEach;
const eachSet = Set.prototype.forEach;
const nativeDate = Date;
const dateTime = Date.prototype.getTime;
const maxBufferSize = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,"maxByteLength")?.get;
const bufferSize = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength")!.get!;
const viewBuffer = Object.getOwnPropertyDescriptor(DataView.prototype, "buffer")!.get!;
const typedBuffer = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), "buffer")!.get!;

export function workerMessageError(cause?:unknown) {
  return new DomError("Unable to deserialize worker message",
    cause === undefined ? "DataCloneError" : {name:"DataCloneError",cause});
}

function unsupported():never {
  throw new DomError("Unsupported or oversized worker message","DataCloneError");
}

export type WorkerTransfer = readonly unknown[] | {transfer?: Iterable<unknown>};
const NativeBuffer = ArrayBuffer;
const Bytes = Uint8Array;

// Keep the file/socket ticket protocol separate from the ordinary clone
// channel. Startup already has both a ticket table and a binary packet.
export function workerTransfers(input:WorkerTransfer, startup=false) {
  const buffers:ArrayBuffer[] = [], handles:unknown[] = [];
  const list = Array.isArray(input) ? input : (input as {transfer?:Iterable<unknown>})?.transfer;
  if (startup && !Array.isArray(input)) unsupported();
  if (list == null) return {buffers,handles};
  const seen = new nativeSet<unknown>();
  for (const item of list) {
    if (seen.size >= 128 || seen.has(item)) unsupported();
    seen.add(item);
    if (item instanceof NativeBuffer) buffers.push(item);
    else handles.push(item);
  }
  if (!startup && handles.length && buffers.length) unsupported();
  validateWorkerBuffers(buffers,startup);
  return {buffers,handles};
}

export function validateWorkerBuffers(buffers:readonly ArrayBuffer[], startup=false) {
  if (!buffers.length) return;
  checkTransfer(buffers);
  let budget = startup ? 262_144 : 65_536;
  for (const buffer of buffers) {
    try {
      budget -= (maxBufferSize ?? bufferSize).call(buffer);
      new Bytes(buffer,0,0);
    } catch { unsupported(); }
    if (budget < 0) unsupported();
  }
}

export function prepareWorkerMessage(input:unknown, remaining = 65_536):unknown {
  const seen = new nativeMap<object,unknown>();
  let left = Math.min(remaining,65_536);
  function charge(size:number) {
    if (size > left) unsupported();
    left -= size;
  }
  function collection(value:object, size:() => number, bytesPerEntry:number) {
    // Intrinsic size checks only the internal slot. Iteration must stay
    // outside this catch so exceptions from nested user getters propagate.
    let count:number;
    try { count = size.call(value); }
    catch { return unsupported(); }
    if (count * bytesPerEntry > left) unsupported();
  }
  function binary(buffer:object) {
    if (seen.has(buffer)) return;
    if (!(buffer instanceof ArrayBuffer)) unsupported();
    // Charge the complete backing buffer once, not each view's visible slice.
    let size:number;
    try {
      size = (maxBufferSize ?? bufferSize).call(buffer);
      // A detached zero-length buffer and a live empty buffer are distinct.
      new Uint8Array(buffer,0,0);
    } catch { return unsupported(); }
    charge(size);
    seen.set(buffer,buffer);
  }
  function visit(value:unknown, depth:number):unknown {
    if (depth > 64) unsupported();
    charge(8);
    if (value == null || typeof value === "boolean" || typeof value === "number") return value;
    if (typeof value === "string") {
      charge(value.length);
      return value;
    }
    if (typeof value === "bigint") {
      // Bound conversion before asking for the size of a potentially huge integer.
      if (BigInt.asIntN(left * 8, value) !== value) unsupported();
      charge(Math.ceil(value.toString(16).length / 2));
      return value;
    }
    if (typeof value !== "object") unsupported();
    checkClone(value);
    if (seen.has(value)) return seen.get(value);
    requireFileTransfer(value);
    requireTransfer(value);
    if (isWorkerKey(value)) unsupported();
    if (value instanceof ArrayBuffer) {
      binary(value);
      return value;
    }
    if (ArrayBuffer.isView(value)) {
      let backing:object;
      try { backing = (value instanceof DataView ? viewBuffer : typedBuffer).call(value); }
      catch { return unsupported(); }
      binary(backing);
      seen.set(value,value);
      return value;
    }
    if (value instanceof nativeDate) {
      // Validate the internal slot instead of handing a prototype lookalike
      // with unchecked enumerable getters to the native clone writer.
      let date:Date;
      try { date = new nativeDate(dateTime.call(value)); }
      catch { return unsupported(); }
      seen.set(value,date);
      return date;
    }
    if (value instanceof nativeMap) {
      collection(value,mapSize,16);
      const copy = new nativeMap<unknown,unknown>();
      seen.set(value,copy);
      eachMap.call(value, (item:unknown,key:unknown) => {
        copy.set(visit(key,depth + 1),visit(item,depth + 1));
      });
      return copy;
    }
    if (value instanceof nativeSet) {
      collection(value,setSize,8);
      const copy = new nativeSet<unknown>();
      seen.set(value,copy);
      eachSet.call(value, (item:unknown) => copy.add(visit(item,depth + 1)));
      return copy;
    }
    // Materialize own enumerable values once, before crossing the native
    // boundary. Getters cannot substitute unchecked values on a second read.
    let copy:object;
    if (Array.isArray(value)) {
      if (value.length > 65_536) unsupported();
      copy = new Array(value.length);
    } else {
      const prototype = Object.getPrototypeOf(value);
      if (prototype !== null && prototype !== Object.prototype) unsupported();
      copy = {};
    }
    seen.set(value,copy);
    for (const key of Object.keys(value)) {
      if (!Object.prototype.hasOwnProperty.call(value,key)) continue;
      charge(key.length);
      const child = visit(Reflect.get(value,key), depth + 1);
      Object.defineProperty(copy,key,{value:child,enumerable:true,configurable:true,writable:true});
    }
    return copy;
  }
  return visit(input,0);
}
