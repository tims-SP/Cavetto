// Spec: docs/specs/node-compat.md
// Only names/indices go through the bounded JSON control channel. SpiderMonkey
// clones binary values. Rust clones key leases, preserving their native policy.
import {requireFileTransfer} from "./file-transfer.ts";
import {checkClone} from "./clone-policy";
type Codec = {
  id(value: object): number | undefined;
  adopt(descriptor: unknown): object;
};
let keys: Codec | undefined;
export function registerWorkerKeys(codec: Codec) { keys = codec; }
// Runtime messages never carry the startup protocol's native key leases.
export function isWorkerKey(value:object):boolean { return keys?.id(value) !== undefined; }

type Ref = {slot: number; key: boolean};
export type Payload = null | string | number | boolean | Ref |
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
export function unpackWorkerData(data: Payload, buffers: unknown[], descriptors: unknown[]) {
  const handles = descriptors.map(d => keys?.adopt(d) ?? fail());
  function unpack(value: Payload): unknown {
    if (value === null || typeof value !== "object") return value;
    if ("items" in value) return value.items.map(unpack);
    if ("fields" in value) return Object.fromEntries(value.fields.map(([k, v]) => [k, unpack(v)]));
    return (value.key ? handles : buffers)[value.slot] ?? fail();
  }
  return unpack(data);
}
