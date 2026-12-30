// Spec: docs/specs/node-compat.md
// Keep the file read capability private, including when Blobs are sliced.
import {DomError} from "./dom-exception";
import {BlockList,cloneBlockList,SocketAddress} from "./net-address.ts";
import {checkGraph,checkTransfer} from "./clone-policy";
import {isTransferSignal,cloneWithSignals} from "./signal-transfer.ts";
export type Segment = {
  size: number;
  read: (offset: number, count: number) => Uint8Array;
  file: boolean;
};
export const storage = new WeakMap<object, Segment[]>();
export function installBlobClone(cloneHistogram: typeof import("./histogram.ts").cloneHistogram) {
  const clone = globalThis.structuredClone;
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
    checkGraph(value,signals);
    // Clone first so failed serialization leaves the source buffers intact.
    const finish = (result:T) => {
      for (const buffer of buffers) transfer?.call(buffer);
      return result;
    };
    if (BlockList.isBlockList(value)) return finish(cloneBlockList(value) as T);
    if (SocketAddress.isSocketAddress(value)) return finish(new SocketAddress(value.toJSON()) as T);
    const histogram=cloneHistogram(value);
    if (histogram) {
      return finish(histogram as T);
    }
    if(DomError.branded(value)) {
      const copy=new DomError(value.message,value.name);
      Object.defineProperty(copy,"stack",{value:value.stack,configurable:true,writable:true});
      return finish(copy as T);
    }
    if (value instanceof Blob && storage.has(value)) {
      if (storage.get(value)?.some(part=>part.file))
        throw Object.assign(new Error("Invalid state: File-backed Blobs are not cloneable"), {code:"ERR_INVALID_STATE"});
      if (value instanceof File) {
        return finish(new File([value],value.name,{type:value.type,lastModified:value.lastModified}) as T);
      }
      return finish(value.slice(0,value.size,value.type) as T);
    }
    if (value instanceof ArrayBuffer && buffers.size === 1 && buffers.has(value) && transfer) {
      return transfer.call(value) as T;
    }
    return finish(signals.size ? cloneWithSignals(clone,value,signals) : clone(value));
  };
}
