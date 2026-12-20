// Spec: docs/specs/node-compat.md
// Keep the file read capability private, including when Blobs are sliced.
import {DomError} from "./dom-exception";
import {checkGraph,checkTransfer} from "./clone-policy";
export type Segment = {
  size: number;
  read: (offset: number, count: number) => Uint8Array;
  file: boolean;
};
export const storage = new WeakMap<object, Segment[]>();
export function installBlobClone(cloneHistogram: typeof import("./histogram.ts").cloneHistogram) {
  const clone = globalThis.structuredClone;
  if (!clone) return;
  globalThis.structuredClone = function structuredClone<T>(value: T, options?: StructuredSerializeOptions): T {
    checkTransfer(options?.transfer??[]);
    checkGraph(value);
    const histogram=cloneHistogram(value);
    if (histogram) {
      if (options?.transfer?.length) clone(null,options);
      return histogram as T;
    }
    if(DomError.branded(value)) {
      if(options?.transfer?.length) clone(null,options);
      const copy=new DomError(value.message,value.name);
      Object.defineProperty(copy,"stack",{value:value.stack,configurable:true,writable:true});
      return copy as T;
    }
    if (value instanceof Blob && storage.has(value)) {
      if (storage.get(value)?.some(part=>part.file))
        throw Object.assign(new Error("Invalid state: File-backed Blobs are not cloneable"), {code:"ERR_INVALID_STATE"});
      if (options !== undefined) clone(null,options);
      return value.slice(0,value.size,value.type) as T;
    }
    return clone(value,options);
  };
}
