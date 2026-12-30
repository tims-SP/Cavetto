// Spec: docs/specs/node-compat.md
import type {EventEmitter} from "node:events";
import {received} from "./argument-errors.ts";

type WarningOptions = {type?: string; code?: string; detail?: string; ctor?: Function};
type WarningTarget = EventEmitter & {
  noDeprecation?: boolean;
  throwDeprecation?: boolean;
  traceProcessWarnings?: boolean;
  traceDeprecation?: boolean;
};

function invalidWarningArgument(name: string, expected: string, actual: unknown, ctor: Function): never {
  const error = Object.assign(new TypeError(`The "${name}" argument must be ${expected}. Received ${received(actual)}`), {
    code: "ERR_INVALID_ARG_TYPE",
  });
  (Error as ErrorConstructor & {captureStackTrace?: (error: Error, ctor: Function) => void}).captureStackTrace?.(error, ctor);
  throw error;
}

export function warningEmitter(target: WarningTarget, schedule: <Args extends unknown[]>(callback: (...args: Args) => void, ...args: Args) => void) {
  function doEmitWarning(warning: Error): void {
    target.emit("warning", warning);
  }
  target.on("warning", function onWarning(warning: unknown) {
    if (!(warning instanceof Error)) return;
    const error: Error & {code?: string; detail?: string} = warning;
    const deprecated = error.name === "DeprecationWarning";
    if (deprecated && target.noDeprecation) return;
    const trace = target.traceProcessWarnings || (deprecated && target.traceDeprecation);
    const stack = trace ? error.stack : undefined;
    const prefix = error.code ? `[${error.code}] ` : "";
    const message = stack || (typeof error.toString === "function" ? error.toString() : Error.prototype.toString.call(error));
    const detailText = typeof error.detail === "string" ? `\n${error.detail}` : "";
    console.warn(`${prefix}${message}${detailText}`);
  });
  return function emitWarning(warning: string | Error, options?: string | WarningOptions | Function, code?: string | Function, ctor?: Function): void {
    if (target.noDeprecation && options === "DeprecationWarning") return;
    let type: unknown = options;
    let detail: string | undefined;
    if (typeof options === "function") {
      ctor = options;
      type = "Warning";
      code = undefined;
    } else if (options !== null && typeof options === "object" && !Array.isArray(options)) {
      ctor = options.ctor;
      code = options.code;
      if (typeof options.detail === "string") detail = options.detail;
      type = options.type || "Warning";
    }
    if (type !== undefined && typeof type !== "string") invalidWarningArgument("type", "of type string", type, emitWarning);
    if (typeof code === "function") {
      ctor = code;
      code = undefined;
    } else if (code !== undefined && typeof code !== "string") {
      invalidWarningArgument("code", "of type string", code, emitWarning);
    }
    let error: Error & {code?: string; detail?: string};
    if (typeof warning === "string") {
      error = new Error(warning);
      error.name = typeof type === "string" && type ? type : "Warning";
      if (code !== undefined) error.code = code;
      if (detail !== undefined) error.detail = detail;
      (Error as ErrorConstructor & {captureStackTrace?: (error: Error, ctor: Function) => void}).captureStackTrace?.(error, ctor || emitWarning);
    } else if (warning instanceof Error) {
      error = warning;
    } else {
      invalidWarningArgument("warning", "of type string or an instance of Error", warning, emitWarning);
    }
    if (error.name === "DeprecationWarning") {
      if (target.noDeprecation) return;
      if (target.throwDeprecation) {
        return schedule(() => { throw error; });
      }
    }
    schedule(doEmitWarning, error);
  };
}
