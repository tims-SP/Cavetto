// Spec: docs/specs/node-compat.md
import {checkTargetLimit, setTargetLimit} from "./event-target-limits.ts";
import {AbortController as BaseController, AbortSignal as BaseSignal} from "abort-controller";

// Keep EventTarget listener introspection in sync with once/removal semantics.
type Handler = EventListenerOrEventListenerObject;
function trackAbortListeners(signal: EventTarget) {
  const add = signal.addEventListener.bind(signal);
  const remove = signal.removeEventListener.bind(signal);
  const entries = new Map<Handler, Map<boolean, EventListener>>();
  let count = 0;
  function forget(fn: Handler, capture: boolean) {
    const variants = entries.get(fn);
    if (variants?.delete(capture)) count--;
    if (!variants?.size) entries.delete(fn);
  }
  Object.defineProperties(signal, {
    listenerCount: {value: (type: string) => type === "abort"
      ? count : 0},
    listeners: {value: (type: string) => type === "abort"
      ? Array.from(entries, ([fn, group]) => Array(group.size).fill(fn)).flat() : []},
    addEventListener: {value(type: string, fn: Handler | null, opts?: AddEventListenerOptions | boolean) {
      if (type !== "abort" || !fn) return add(type, fn, opts);
      const capture = typeof opts === "boolean" ? opts : !!opts?.capture;
      const once = typeof opts === "object" && !!opts?.once;
      const group = entries.get(fn) ?? new Map<boolean, EventListener>();
      if (group.has(capture)) return;
      const invoke = (event: Event) => {
        if (once) forget(fn, capture);
        if (typeof fn === "function") fn.call(signal, event);
        else fn.handleEvent(event);
      };
      add(type, invoke, opts);
      group.set(capture, invoke);
      entries.set(fn, group);
      count++;
      checkTargetLimit(signal, type, count, "[AbortSignal]");
    }},
    removeEventListener: {value(type: string, fn: Handler | null, opts?: EventListenerOptions | boolean) {
      if (type !== "abort" || !fn) return remove(type, fn, opts);
      const capture = typeof opts === "boolean" ? opts : !!opts?.capture;
      const invoke = entries.get(fn)?.get(capture);
      if (invoke) remove(type, invoke, opts);
      forget(fn, capture);
    }},
  });
}

// Ordinary dispatch removes completed waits. Only waits skipped by
// stopImmediatePropagation remain after the base controller returns.
const abortFallbacks = new WeakMap<AbortSignal | BaseSignal, Set<() => void>>();

export function resistAbort(signal: AbortSignal, listener: () => void) {
  let fallbacks = abortFallbacks.get(signal);
  if (!fallbacks) abortFallbacks.set(signal, fallbacks = new Set());
  const fallback = () => listener();
  fallbacks.add(fallback);
  signal.addEventListener("abort", listener, {once: true});
  return () => {
    signal.removeEventListener("abort", listener);
    fallbacks.delete(fallback);
  };
}

// Retain the same signal identity as readable-stream and other bundled packages.
export class AbortController extends BaseController {
  #reason: unknown;
  constructor() {
    super();
    setTargetLimit(this.signal, 0);
    trackAbortListeners(this.signal as unknown as EventTarget);
    Object.defineProperties(this.signal, {
      reason: {get: () => this.#reason},
      throwIfAborted: {value: () => {
        if (this.signal.aborted) throw this.#reason;
      }},
    });
  }

  override abort(reason: unknown = new DOMException("This operation was aborted","AbortError")) {
    if (this.signal.aborted) return;
    this.#reason = reason;
    super.abort();
    const fallbacks = abortFallbacks.get(this.signal);
    if (!fallbacks) return;
    abortFallbacks.delete(this.signal);
    for (const listener of fallbacks) listener();
  }
}

export const AbortSignal = Object.assign(BaseSignal, {
  abort(reason?: unknown) {
    const controller = new AbortController();
    controller.abort(reason);
    return controller.signal;
  },
  timeout(delay: number) {
    if (!Number.isInteger(delay) || delay < 0 || delay > 0xffffffff) {
      throw Object.assign(new RangeError("Invalid abort timeout"), {code: "ERR_OUT_OF_RANGE"});
    }
    if (typeof setTimeout !== "function") {
      throw Object.assign(new Error("Timer provider unavailable"), {code: "ENOTSUP"});
    }
    const controller = new AbortController();
    setTimeout(() => {
      controller.abort(new DOMException("The operation was aborted due to timeout","TimeoutError"));
    }, delay).unref();
    return controller.signal;
  },
  any(signals: globalThis.AbortSignal[]) {
    if (!Array.isArray(signals) || !signals.every(signal => signal instanceof BaseSignal)) {
      throw Object.assign(new TypeError("Expected AbortSignal array"), {code: "ERR_INVALID_ARG_TYPE"});
    }
    const controller = new AbortController();
    const aborted = signals.find(signal => signal.aborted);
    if (aborted) {
      controller.abort(aborted.reason);
      return controller.signal;
    }
    const remove: (() => void)[] = [];
    for (const signal of new Set(signals)) {
      const notify = () => {
        for (const cleanup of remove) cleanup();
        controller.abort(signal.reason);
      };
      signal.addEventListener("abort", notify, {once: true});
      remove.push(() => signal.removeEventListener("abort", notify));
    }
    return controller.signal;
  },
});

type Watch = {signal:WeakRef<globalThis.AbortSignal>,listener:()=>void};
const watches = typeof FinalizationRegistry==="function" ?
  new FinalizationRegistry<Watch>(({signal,listener})=>signal.deref()?.removeEventListener("abort",listener)) : undefined;

// Keep the closure separate from the caller's stack and never retain the resource.
function waitForAbort(signal:globalThis.AbortSignal,ref:WeakRef<object>|undefined) {
  let listener:()=>void;
  const done=new Promise<void>(resolve=>{
    listener=()=>{
      if(ref) watches?.unregister(ref);
      if(!ref || ref.deref()!==undefined) resolve();
    };
    signal.addEventListener("abort",listener,{once:true});
  });
  return {done,listener:listener!};
}

export async function aborted(signal:globalThis.AbortSignal,resource:object) {
  if(!(signal instanceof BaseSignal)) throw Object.assign(new TypeError("signal is not of type AbortSignal."),{code:"ERR_INVALID_ARG_TYPE"});
  if(!resource || (typeof resource!=="object" && typeof resource!=="function")) {
    throw Object.assign(new TypeError('The "resource" argument must be of type object.'),{code:"ERR_INVALID_ARG_TYPE"});
  }
  if(signal.aborted) return;
  const ref=typeof WeakRef==="function" ? new WeakRef(resource) : undefined;
  const {done,listener}=waitForAbort(signal,ref);
  if(ref) watches?.register(resource,{signal:new WeakRef(signal),listener},ref);
  return done;
}
