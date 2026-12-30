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
  globalThis.structuredClone = function structuredClone<T>(value: T, options?: StructuredSerializeOptions): T {
    if (arguments.length === 0) {
      throw Object.assign(new TypeError("The value argument must be specified"), {code:"ERR_MISSING_ARGS"});
    }
    const list = Array.from(options?.transfer ?? []);
    checkTransfer(list);
    const buffers = new Set<ArrayBuffer>();
    const signals = new Set<globalThis.AbortSignal>();
    for (const item of list) {
      if (isTransferSignal(item)) {
        if (signals.has(item)) throw new DomError("Transfer list contains duplicate AbortSignal","DataCloneError");
        signals.add(item);
        continue;
      }
      if (!(item instanceof ArrayBuffer) || buffers.has(item) || !transfer) {
        throw new DomError("Invalid transfer list","DataCloneError");
      }
      try { new Uint8Array(item,0,0); }
      catch { throw new DomError("Detached ArrayBuffer","DataCloneError"); }
      buffers.add(item);
    }
    const copies = new Map<object,object>();
    checkGraph(value, signals, item => {
      const copy = cloneBlockList(item) ?? cloneSocketAddress(item) ?? cloneHistogram?.(item)
        ?? cloneDomError(item) ?? cloneBlob(item);
      if (!copy) return false;
      set.call(copies, item, copy);
      return true;
    });
    // Clone first so failed serialization leaves the source buffers intact.
    const finish = (result:T) => {
      for (const buffer of buffers) transfer?.call(buffer);
      return result;
    };
    if (!signals.size && value && typeof value === "object") {
      // A DOMException cause can point back to the root or share an object
      // with another host. Leave those edges to the single graph copy.
      const copy: object | undefined = get.call(copies, value);
      if (copy && !(copy instanceof Error && hasOwn(value,"cause"))) return finish(copy as T);
      if (value instanceof ArrayBuffer && buffers.size === 1 && buffers.has(value) && transfer) {
        return transfer.call(value) as T;
      }
    }
    return finish(copies.size || signals.size ? cloneWithHosts(clone,value,signals,copies) : clone(value));
  };
}
