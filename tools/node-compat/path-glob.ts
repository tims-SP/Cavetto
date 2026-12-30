// Spec: docs/specs/node-compat.md
import {minimatch} from "minimatch";
import {received} from "./argument-errors.ts";

export function matchesGlob(win32: boolean) {
  return (path: string, pattern: string) => {
    for (const [name,value] of Object.entries({path,pattern})) {
      if (typeof value !== "string") {
        throw Object.assign(new TypeError(`The "${name}" argument must be of type string. Received ${received(value)}`),
          {code:"ERR_INVALID_ARG_TYPE"});
      }
    }
    return minimatch(path,pattern,{
      platform:win32 ? "win32" : "linux", windowsPathsNoEscape:true,
      nocase:false, nocaseMagicOnly:true, nocomment:true, nonegate:true, optimizationLevel:2,
    });
  };
}
