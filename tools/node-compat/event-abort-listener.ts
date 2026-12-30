// Spec: docs/specs/node-compat.md
// A Worker can register protected stream listeners without installing the
// main realm's async_hooks provider or the rest of the events module.
import {resistAbort, rollbackUntrackedAbort} from "./abort.ts";
import {received} from "./argument-errors.ts";

// Internal subscribers always pass a fresh callback, so a failed add on
// a foreign signal cannot share a pre-existing slot. Public callbacks can
// share one and must use resistAbort's tracked rollback alone.
export function watchAbort(signal: AbortSignal, listener: EventListener) {
  try { return resistAbort(signal, listener); }
  catch (error) {
    try { rollbackUntrackedAbort(signal, listener); }
    catch { /* Preserve the original registration error. */ }
    throw error;
  }
}

export function addAbortListener(signal: AbortSignal, listener: EventListener) {
  if (typeof signal !== "object" || signal === null || !("aborted" in signal)) {
    throw invalidArg(`The "signal" argument must be an instance of AbortSignal. Received ${received(signal)}`);
  }
  if (typeof listener !== "function") {
    throw invalidArg(`The "listener" argument must be of type function. Received ${received(listener)}`);
  }
  let remove: (() => void) | undefined;
  if (signal.aborted) queueMicrotask(() => Reflect.apply(listener, undefined, []));
  else {
    resistAbort(signal, listener);
    remove = () => signal.removeEventListener("abort", listener);
  }
  return {
    __proto__: null,
    [Symbol.dispose]() {
      remove?.();
    },
  };
}

export function invalidArg(message: string) {
  const error = Object.assign(new TypeError(message), {code: "ERR_INVALID_ARG_TYPE"});
  Object.defineProperty(error, "toString", {
    value() {return this.name+" ["+this.code+"]: "+this.message;},
    configurable: true, writable: true,
  });
  return error;
}
