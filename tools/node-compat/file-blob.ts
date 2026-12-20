// Spec: docs/specs/node-compat.md
import {Blob} from "./binary.ts";
import {storage} from "./blob-storage.ts";
import {resolve} from "node:path";

export function openAsBlob(fs: typeof import("node:fs"), path: string, options: {type?: string} = {}) {
  if (!options || typeof options !== "object" || (options.type !== undefined && typeof options.type !== "string"))
    throw Object.assign(new TypeError("Invalid Blob options"),{code:"ERR_INVALID_ARG_TYPE"});
  const absolute = resolve(path);
  const initial = fs.statSync(absolute);
  const blob = new Blob([],options);
  const check = (fd: number) => {
    const current = fs.fstatSync(fd);
    if (current.dev !== initial.dev || current.ino !== initial.ino ||
        current.mtimeMs !== initial.mtimeMs || current.size !== initial.size) throw Error("File changed");
  };
  function read(offset: number,count: number) {
    try {
      const fd = fs.openSync(absolute,"r");
      try {
        check(fd);
        const chunk = new Uint8Array(count);
        if (count && fs.readSync(fd,chunk,0,count,offset) !== count) throw Error("Short read");
        check(fd);
        return chunk;
      } finally {fs.closeSync(fd);}
    } catch (cause) {
      throw Object.assign(new Error("The blob could not be read",{cause}),{name:"NotReadableError"});
    }
  }
  storage.set(blob,[{file:true,size:initial.size,read}]);
  return Promise.resolve(blob);
}
