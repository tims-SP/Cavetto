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
  return restoreWorkerGraph(buffers[data.startup] as WorkerGraph,[...buffers.slice(0,data.startup),...keys],used);
}

export type WorkerGraph = {value:unknown;markers:object[]};
export function restoreWorkerGraph(packet:WorkerGraph,leases:readonly unknown[],used?:Set<unknown>) {
  if (!packet || !Array.isArray(packet.markers) || packet.markers.length !== leases.length) fail();
  if (!leases.length) return packet.value;
  const replacements = new Map<object,unknown>();
  for (let index=0; index<leases.length; index++) {
    const marker = packet.markers[index];
    if (!marker || typeof marker !== "object" || replacements.has(marker)) fail();
    replacements.set(marker,leases[index]);
  }
  const seen = new Set<object>();
  function restore(value:unknown):unknown {
    if (!value || typeof value !== "object") return value;
    if (replacements.has(value)) {
      const replacement = replacements.get(value);
      used?.add(replacement);
      return replacement;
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
  return restore(packet.value);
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
