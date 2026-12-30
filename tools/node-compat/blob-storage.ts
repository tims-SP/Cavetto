// Spec: docs/specs/node-compat.md
// Keep the file read capability private, including when Blobs are sliced.
import {DomError,cloneDomError} from "./dom-exception";
import {cloneBlockList,cloneSocketAddress} from "./net-address.ts";
import {checkGraph,checkTransfer} from "./clone-policy";
import {isTransferSignal,cloneWithHosts} from "./signal-transfer.ts";
export type Segment = {
  size: number;
  read: (offset: number, count: number) => Uint8Array;
  file: boolean;
};
const records = new WeakMap<object, Segment[]>();
export const storage = {get:records.get.bind(records), set:records.set.bind(records), has:records.has.bind(records)};

// binary.ts is also spread onto node:buffer. Keep its private copier here.
type BlobCopier = (value: object, parts: Segment[]) => object;
let copyBlob: BlobCopier;
export function registerBlobCopier(copy: BlobCopier) { copyBlob = copy; }

// The port module owns the peer and queue tables. The clone adapter only
// needs replacement identities and the admission/commit boundary.
type PortCopies = {ports:object[]; unused:object[]};
type PortCodec = {
  has(item:unknown):boolean;
  prepare(items:unknown[],copies:Map<object,object>):{
    validate():void; commit(used:Set<object>,mail?:PortCopies):void;
  };
};
let portCodec: PortCodec | undefined;
export function registerPortCodec(codec: PortCodec) { portCodec = codec; }
export let cloneForPort:<T>(value:T,list:readonly unknown[],validate?:()=>void,mail?:PortCopies)=>T;

function cloneBlob(value: object) {
  const parts = storage.get(value);
  if (!parts) return;
  for (let i = 0; i < parts.length; i++) {
    if (parts[i]!.file)
      throw Object.assign(new Error("Invalid state: File-backed Blobs are not cloneable"), {code:"ERR_INVALID_STATE"});
  }
  return copyBlob(value, parts);
}

export function installBlobClone(cloneHistogram?: typeof import("./histogram.ts").cloneHistogram) {
  const clone = globalThis.structuredClone;
  const {get, set} = Map.prototype;
  const hasOwn = Object.hasOwn;
  if (!clone) return;
  const transfer = Reflect.get(ArrayBuffer.prototype,"transfer") as ((this:ArrayBuffer)=>ArrayBuffer) | undefined;
  const byteLength = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,"byteLength")!.get!;
  const Bytes = Uint8Array, apply = Reflect.apply;
  const {has, add, forEach} = Set.prototype;
  function checkedBuffer(item: unknown): asserts item is ArrayBuffer {
    // A lookalike inheriting ArrayBuffer.prototype can be treated as an
    // array-like by Uint8Array. Check the internal slot before probing liveness.
    try { apply(byteLength, item, []); }
    catch { throw new DomError("Invalid transfer list","DataCloneError"); }
    try { new Bytes(item as ArrayBuffer,0,0); }
    catch { throw new DomError("Detached ArrayBuffer","DataCloneError"); }
  }
  function move(buffer: ArrayBuffer) {
    try { return apply(transfer!,buffer,[]); }
    catch { throw new DomError("ArrayBuffer cannot be transferred","DataCloneError"); }
  }
  globalThis.structuredClone = function structuredClone<T>(value: T, options?: StructuredSerializeOptions): T {
    if (arguments.length === 0) {
      throw Object.assign(new TypeError("The value argument must be specified"), {code:"ERR_MISSING_ARGS"});
    }
    return cloneForPort(value,Array.from(options?.transfer ?? []));
  };
  cloneForPort = function<T>(value:T,list:readonly unknown[],validate?:()=>void,mail?:PortCopies):T {
    checkTransfer(list);
    const buffers = new Set<ArrayBuffer>();
    const signals = new Set<globalThis.AbortSignal>();
    const ports:unknown[] = [];
    for (const item of list) {
      if (portCodec?.has(item)) {
        ports.push(item);
        continue;
      }
      if (isTransferSignal(item)) {
        if (has.call(signals,item)) throw new DomError("Transfer list contains duplicate AbortSignal","DataCloneError");
        add.call(signals,item);
        continue;
      }
      if (!transfer || has.call(buffers,item)) throw new DomError("Invalid transfer list","DataCloneError");
      checkedBuffer(item);
      add.call(buffers,item);
    }
    const copies = new Map<object,object>();
    const handoff = ports.length ? portCodec!.prepare(ports,copies) : undefined;
    const used = handoff ? new Set<object>() : undefined;
    checkGraph(value, signals, item => {
      if (portCodec?.has(item)) {
        if (!get.call(copies,item)) throw new DomError("MessagePort must be transferred","DataCloneError");
        return true;
      }
      const copy = cloneBlockList(item) ?? cloneSocketAddress(item) ?? cloneHistogram?.(item)
        ?? cloneDomError(item) ?? cloneBlob(item);
      if (!copy) return false;
      set.call(copies, item, copy);
      return true;
    });
    // Clone first so failed serialization leaves the source buffers intact.
    const finish = (result:T) => {
      // A source getter can detach a later entry while the engine clones
      // the graph. Recheck the whole set before moving the first buffer.
      checkTransfer(list);
      forEach.call(buffers,checkedBuffer);
      handoff?.validate();
      validate?.();
      forEach.call(buffers,move);
      handoff?.commit(used!,mail);
      return result;
    };
    if (!signals.size && value && typeof value === "object") {
      // A DOMException cause can point back to the root or share an object
      // with another host. Leave those edges to the single graph copy.
      const copy: object | undefined = get.call(copies, value);
      if (copy && !(copy instanceof Error && hasOwn(value,"cause"))) {
        if (used) add.call(used,copy);
        return finish(copy as T);
      }
      if (!handoff && !validate && buffers.size === 1 && has.call(buffers,value)) {
        checkedBuffer(value);
        return move(value) as T;
      }
    }
    return copies.size || signals.size
      ? cloneWithHosts(clone,value,signals,copies,finish,used)
      : finish(clone(value));
  };
}
