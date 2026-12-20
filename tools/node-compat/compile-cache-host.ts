// Spec: docs/specs/node-compat.md
let compileCacheHostCall: ((op: string, ...args: unknown[]) => unknown) | undefined;

type CompileCacheHostOperation = "compile_cache_enable" | "compile_cache_flush";

export function setup(call: (op: CompileCacheHostOperation, ...args: unknown[]) => unknown): void {
  if (typeof call !== "function") {
    throw Object.assign(new TypeError("call should be a function"), {code: "ERR_INVALID_ARG_TYPE"});
  }
  compileCacheHostCall = (op: string, ...args: unknown[]) => {
    if (op !== "compile_cache_enable" && op !== "compile_cache_flush") {
      throw Object.assign(new Error("Unsupported compile cache operation"), {code: "ERR_INVALID_ARG_VALUE"});
    }
    return call(op, ...args);
  };
}

export function call(op: CompileCacheHostOperation, ...args: unknown[]): unknown {
  if (compileCacheHostCall === undefined) {
    throw Object.assign(new Error("Compile cache is not available in this environment"), {code: "ERR_COMPILE_CACHE_UNAVAILABLE"});
  }
  return compileCacheHostCall(op, ...args);
}
