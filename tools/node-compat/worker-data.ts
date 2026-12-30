// Spec: docs/specs/node-compat.md
// Only names/indices go through the bounded JSON control channel. SpiderMonkey
// clones startup graphs. Rust clones key leases, preserving their native policy.
import {requireFileTransfer} from "./file-transfer.ts";
import {checkClone} from "./clone-policy";
import {requireTransfer} from "./signal-transfer.ts";
const stringPrototype = String.prototype;
type Codec = {
  id(value: object): number | undefined;
  adopt(descriptor: unknown): object;
};
let keys: Codec | undefined;
export function registerWorkerKeys(codec: Codec) { keys = codec; }
// Runtime messages never carry the startup protocol's native key leases.
export function workerKeyId(value:object) { return keys?.id(value); }
export function isWorkerKey(value:object):boolean { return workerKeyId(value) !== undefined; }

type Ref = {slot: number; key: boolean};
export type Startup = {startup:number;metadata:number};
export type Payload = null | string | number | boolean | Ref | Startup |
  {items: Payload[]} | {fields: [string, Payload][]};

function fail(): never {
  throw Object.assign(new TypeError("Unsupported worker startup data"), {
    name: "DataCloneError", code: "ERR_WORKER_UNSUPPORTED_DATA",
  });
}
export function packWorkerData(input: unknown, transfers: readonly object[] = []) {
  const buffers: object[] = [...transfers];
  const ids: number[] = [];
  const seen = new Set<object>();
  const slots = new Map<object, Ref>();
  transfers.forEach((value,slot)=>slots.set(value,{slot,key:false}));
  let bytes = 0;
  function pack(value: unknown, depth: number): Payload {
    if (depth > 50) fail();
    if (value === null || typeof value === "string" || typeof value === "boolean") return value;
    if (typeof value === "number" && Number.isFinite(value)) return value;
    if (typeof value !== "object") fail();
    checkClone(value);
    const prior = slots.get(value);
    if (prior) return {...prior};
    requireFileTransfer(value);
    requireTransfer(value);
    const id = keys?.id(value);
    if (id !== undefined || value instanceof ArrayBuffer || ArrayBuffer.isView(value) ||
        (typeof SharedArrayBuffer === "function" && value instanceof SharedArrayBuffer)) {
      let ref: Ref;
      if (id !== undefined) {
        if (ids.length >= 128) fail();
        ref = {slot: ids.push(id) - 1, key: true};
      } else {
        const binary = value as ArrayBuffer | ArrayBufferView;
        bytes += ArrayBuffer.isView(binary) ? binary.buffer.byteLength : binary.byteLength;
        if (bytes > 256 * 1024 || buffers.length >= 128) fail();
        ref = {slot: buffers.push(value) - 1, key: false};
      }
      slots.set(value, ref);
      return ref;
    }
    if (seen.has(value)) fail();
    seen.add(value);
    if (Array.isArray(value)) return {items: value.map(v => pack(v, depth + 1))};
    if (![null, Object.prototype].includes(Object.getPrototypeOf(value))) fail();
    return {fields: Object.entries(value).map(([k, v]) => [k, pack(v, depth + 1)])};
  }
  return {data: pack(input, 0), ids, buffers};
}
// Native structured clone preserves marker identity, including in Map keys
// and cycles. Only the marker table can name a validated ticket or key.
// A caller's object with the same properties remains an ordinary object.
function restoreStartup(data:Startup,buffers:unknown[],keys:object[],used?:Set<unknown>) {
  if (buffers.length !== data.startup+1) fail();
  const graph = buffers[data.startup] as WorkerGraph & {queueErrors?:WorkerError[]};
  if (!graph) fail();
  const records = Object.hasOwn(graph,"queueErrors") ? graph.queueErrors : [];
  if (!Array.isArray(records) ||
      (records.length && !Array.isArray((graph.value as {portQueues?:unknown})?.portQueues))) fail();
  return restoreWorkerGraph(graph,[...buffers.slice(0,data.startup),...keys],used,records);
}

const errorTypes = {
  Error, EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError,
  AggregateError: typeof AggregateError === "function" ? AggregateError : undefined,
};
type ErrorName = keyof typeof errorTypes;
const prototypes = new Map<object,ErrorName>();
for (const name of Object.keys(errorTypes) as ErrorName[]) {
  const Type = errorTypes[name];
  if (Type) prototypes.set(Type.prototype,name);
}
export function workerErrorName(value:object) {
  return prototypes.get(Object.getPrototypeOf(value));
}

// Each record is itself the identity marker in the native clone. Only
// entries in the private table become Errors, never a user-shaped object.
export type WorkerError = {
  name:ErrorName; message:string|undefined; stack:string|undefined;
  hasCause:boolean; cause:unknown; errors:unknown;
};
type ErrorEntry = {record:WorkerError; error:Error};
function materialize(record:WorkerError):ErrorEntry {
  const {name,message,stack,hasCause,errors} = record;
  if (!Object.hasOwn(errorTypes,name) || typeof hasCause !== "boolean" ||
      (message !== undefined && typeof message !== "string") ||
      (stack !== undefined && typeof stack !== "string")) fail();
  let error:Error;
  if (name === "AggregateError") {
    if (!errorTypes.AggregateError || !Array.isArray(errors)) fail();
    error = new errorTypes.AggregateError([],message);
  } else {
    if (errors !== undefined) fail();
    error = new errorTypes[name](message);
  }
  // Do not expose the receive callback as the sender's stack or location.
  Object.defineProperty(error,"stack",{value:stack,writable:true,configurable:true});
  for (const key of ["fileName","lineNumber","columnNumber"]) Reflect.deleteProperty(error,key);
  return {record,error};
}

export type WorkerGraph = {value:unknown;markers:object[]};
// The envelope is present even for an ordinary array supplied by the user.
// The transfer-ticket table stays outside it and is never user data.
export type WorkerMessage = [unknown] | [unknown,WorkerError[]];
export function restoreOrdinaryMessage(packet:unknown,markers:object[]=[],leases:readonly unknown[]=[],used?:Set<unknown>) {
  if (!Array.isArray(packet) || (packet.length !== 1 && packet.length !== 2)) fail();
  const records = packet.length === 2 ? packet[1] : [];
  if (!Array.isArray(records)) fail();
  return restoreWorkerGraph({value:packet[0],markers},leases,used,records);
}

function restoreWorkerGraph(packet:WorkerGraph,leases:readonly unknown[],used?:Set<unknown>,records:WorkerError[]=[]) {
  if (!packet || !Array.isArray(packet.markers) || packet.markers.length !== leases.length) fail();
  if (!leases.length && !records.length) return packet.value;
  const replacements = new Map<object,unknown>();
  for (let index=0; index<leases.length; index++) {
    const marker = packet.markers[index];
    if (!marker || typeof marker !== "object" || replacements.has(marker)) fail();
    replacements.set(marker,leases[index]);
  }
  const errors = new Map<object,ErrorEntry>();
  for (const record of records) {
    if (!record || typeof record !== "object" || replacements.has(record) || errors.has(record)) fail();
    errors.set(record,materialize(record));
  }
  const pending:ErrorEntry[] = [];
  const seen = new Set<object>();
  function restore(value:unknown):unknown {
    if (!value || typeof value !== "object") return value;
    if (replacements.has(value)) {
      const replacement = replacements.get(value);
      used?.add(replacement);
      return replacement;
    }
    const entry = errors.get(value);
    if (entry) {
      if (!seen.has(value)) {
        seen.add(value);
        pending.push(entry);
      }
      return entry.error;
    }
    // Indexed characters of a boxed string cannot contain ticket markers.
    if (seen.has(value) || ArrayBuffer.isView(value) || Object.getPrototypeOf(value) === stringPrototype) return value;
    seen.add(value);
    if (value instanceof Map) {
      const entries=[...value];
      value.clear();
      for (const [key,item] of entries) value.set(restore(key),restore(item));
    } else if (value instanceof Set) {
      const entries=[...value];
      value.clear();
      for (const item of entries) value.add(restore(item));
    } else {
      for (const key of Object.keys(value)) {
        const item = Reflect.get(value,key);
        const result = restore(item);
        if (result !== item) Object.defineProperty(value,key,{value:result});
      }
    }
    return value;
  }
  const result = restore(packet.value);
  // Resolve only reachable entries. A cause can point to its own Error,
  // to another record or to a transferred port buried in a Map key.
  for (const {record,error} of pending) {
    if (record.hasCause) {
      Object.defineProperty(error,"cause",{value:restore(record.cause),writable:true,configurable:true});
    }
    if (record.name === "AggregateError") {
      Object.defineProperty(error,"errors",{value:restore(record.errors),writable:true,configurable:true});
    }
  }
  return result;
}

export function unpackWorkerData(data: Payload, buffers: unknown[], descriptors: unknown[], used?:Set<unknown>) {
  const handles = descriptors.map(d => keys?.adopt(d) ?? fail());
  function unpack(value: Payload): unknown {
    if (value === null || typeof value !== "object") return value;
    if ("startup" in value) return restoreStartup(value,buffers,handles,used);
    if ("items" in value) return value.items.map(unpack);
    if ("fields" in value) return Object.fromEntries(value.fields.map(([k, v]) => [k, unpack(v)]));
    const replacement = (value.key ? handles : buffers)[value.slot] ?? fail();
    used?.add(replacement);
    return replacement;
  }
  return unpack(data);
}
