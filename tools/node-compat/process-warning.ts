// Spec: docs/specs/node-compat.md
import type {EventEmitter} from "node:events";

type WarningOptions = {type?: string; code?: string; detail?: string};

export function warningEmitter(target: EventEmitter, schedule: (callback: () => void) => void) {
  return function emitWarning(warning: string | Error, options: string | WarningOptions = {}, code?: string): void {
    const opts = typeof options === "string" ? {type: options, code} : options;
    const error = warning instanceof Error ? warning : Object.assign(new Error(String(warning)), {
      name: opts.type ?? "Warning", code: opts.code, detail: "detail" in opts ? opts.detail : undefined,
    });
    schedule(() => {
      if (!target.emit("warning", error)) console.warn(String(error));
    });
  };
}
