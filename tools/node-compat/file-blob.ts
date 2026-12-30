// Spec: docs/specs/node-compat.md
import {Blob} from "./binary.ts";
import {storage} from "./blob-storage.ts";
import type {PathLike} from "node:fs";
import {DomError} from "./dom-exception.ts";
import {invalidType} from "./module-errors.ts";

export function openAsBlob(fs: typeof import("node:fs"), locate: () => PathLike, options: {type?: string} = {}) {
  if (!options || typeof options !== "object" || Array.isArray(options))
    throw invalidType("options", "object", options);
  const type = options.type || "";
  if (typeof type !== "string") throw invalidType("options.type", "string", type);
  const absolute = locate();
  const initial = fs.statSync(absolute, {bigint:true});
  const size = Number(initial.size);
  if (!Number.isSafeInteger(size)) throw new DomError("The blob could not be read", "NotReadableError");
  const blob = new Blob([], {type});
  const check = (fd: number) => {
    // Inodes and nanosecond mtimes can both exceed Number's exact range.
    const current = fs.fstatSync(fd, {bigint:true});
    if (current.dev !== initial.dev || current.ino !== initial.ino ||
        current.mtimeNs !== initial.mtimeNs || current.size !== initial.size) throw Error("File changed");
  };
  function read(offset: number,count: number) {
    try {
      const fd = fs.openSync(absolute,"r");
      try {
        check(fd);
        const chunk = new Uint8Array(count);
        let done = 0;
        while (done < count) {
          const length = fs.readSync(fd, chunk, done, count - done, offset + done);
          if (!Number.isInteger(length) || length <= 0 || length > count - done) throw Error("Short read");
          done += length;
        }
        check(fd);
        return chunk;
      } finally {fs.closeSync(fd);}
    } catch (cause) {
      throw new DomError("The blob could not be read", {name:"NotReadableError", cause});
    }
  }
  storage.set(blob,[{file:true,size,read}]);
  return Promise.resolve(blob);
}
