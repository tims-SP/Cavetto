// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";
import {checkTargetLimit, setTargetLimit} from "./event-target-limits.ts";
import {AbortController as BaseController, AbortSignal as BaseSignal} from "abort-controller";

export const resistantOption = Symbol("resistant");
export type ResistantOptions = AddEventListenerOptions & {[resistantOption]?: boolean};

// Keep EventTarget listener introspection in sync with once/removal semantics.
type Handler = EventListenerOrEventListenerObject;
function trackAbortListeners(signal: EventTarget) {
  const add = signal.addEventListener.bind(signal);
  const remove = signal.removeEventListener.bind(signal);
  const entries = new Map<Handler, Map<boolean, EventListener>>();
  const ordered = new Map<EventListener, Handler>();
  let current: Event | undefined;
  let recording = false;
  const resistant = new Set<EventListener>();
  const cleanups = new Map<EventListener, Set<() => void>>();
  function forget(fn: Handler, capture: boolean) {
    const variants = entries.get(fn);
    const entry = variants?.get(capture);
    if (entry && variants?.delete(capture)) {
      ordered.delete(entry);
      resistant.delete(entry);
      const releases = cleanups.get(entry);
      cleanups.delete(entry);
      if (!variants.size) entries.delete(fn);
      if (releases) for (const release of releases) release();
    }
  }
  // A manually dispatched event must not consume the recorder. Capture the
  // controller's event before onabort can stop delivery to protected listeners.
  function record(event: Event) {
    if (recording) current ??= event;
  }
  add("abort", record);
  let handler: unknown;
  const wrappedHandler: EventListener = (event: Event) => {
    if (typeof handler === "function") handler.call(signal, event);
  };
  const count = () => ordered.size -
    (typeof handler !== "function" && entries.get(wrappedHandler)?.has(false) ? 1 : 0);
  Object.defineProperties(signal, {
    onabort: {
      configurable: true,
      enumerable: true,
      get: () => handler ?? null,
      set(value: unknown) {
        const active = typeof handler === "function";
        handler = value;
        if (typeof handler !== "function") return;
        if (!entries.get(wrappedHandler)?.has(false)) {
          signal.addEventListener("abort", wrappedHandler);
        } else if (!active) {
          checkTargetLimit(signal, "abort", count(), "[AbortSignal]");
        }
      },
    },
    listenerCount: {value: (type: string) => type === "abort"
      ? count() : 0},
    listeners: {value: (type: string) => type === "abort"
      ? Array.from(ordered.values()) : []},
    addEventListener: {configurable:true, writable:true, value(type: string, fn: Handler | null, opts?: ResistantOptions | boolean) {
      if (type !== "abort") return add(type, fn, opts);
      const capture = typeof opts === "boolean" ? opts : !!opts?.capture;
      const once = typeof opts === "object" && !!opts?.once;
      const passive = typeof opts === "object" && !!opts?.passive;
      const isResistant = typeof opts === "object" && !!opts?.[resistantOption];
      const stop = typeof opts === "object" ? opts?.signal : undefined;
      if (stop !== undefined) {
        try {
          baseAborted.call(stop);
        } catch {
          throw Object.assign(new TypeError('The "options.signal" argument must be an instance of AbortSignal. Received ' + received(stop)),
            {code: "ERR_INVALID_ARG_TYPE"});
        }
        if (signalAborted(stop)) return;
      }
      if (!fn) return add(type, fn, opts);
      let bound: EventListener | undefined;
      const release = stop && resistAbort(stop, () => {
        if (!bound || entries.get(fn)?.get(capture) !== bound) return;
        remove(type, bound, capture);
        forget(fn, capture);
      });
      const group = entries.get(fn) ?? new Map<boolean, EventListener>();
      const existing = group.get(capture);
      if (existing) {
        bound = existing;
        if (release) {
          const releases = cleanups.get(existing) ?? new Set<() => void>();
          releases.add(release);
          cleanups.set(existing, releases);
        }
        return;
      }
      const invoke = (event: Event) => {
        // The base dispatcher may have retained a listener removed by an earlier callback.
        if (entries.get(fn)?.get(capture) !== invoke) return;
        if (once) forget(fn, capture);
        if (typeof fn === "function") fn.call(signal, event);
        else fn.handleEvent(event);
      };
      try {
        add(type, invoke, {capture, once, passive});
      } catch (error) {
        release?.();
        throw error;
      }
      bound = invoke;
      if (release) cleanups.set(invoke, new Set([release]));
      group.set(capture, invoke);
      if (isResistant) resistant.add(invoke);
      entries.set(fn, group);
      ordered.set(invoke, fn);
      checkTargetLimit(signal, type, count(), "[AbortSignal]");
    }},
    removeEventListener: {configurable:true, writable:true, value(type: string, fn: Handler | null, opts?: EventListenerOptions | boolean) {
      if (type !== "abort" || !fn) return remove(type, fn, opts);
      const capture = typeof opts === "boolean" ? opts : !!opts?.capture;
      const entry = entries.get(fn)?.get(capture);
      if (entry) remove(type, entry, opts);
      forget(fn, capture);
    }},
  });
  return (dispatch: () => void) => {
    // Listeners registered by a callback must never receive the current abort
    // through the protected fallback, even when propagation was stopped.
    const pending = [...resistant];
    recording = true;
    try {
      dispatch();
    } finally {
      recording = false;
      remove("abort", record);
    }
    const event = current;
    current = undefined;
    if (!event) return;
    // Ordinary dispatch already removed once listeners. Deliver the original
    // event only to protected registrations skipped by stopImmediatePropagation.
    for (const invoke of pending) {
      if (!resistant.has(invoke)) continue;
      remove("abort", invoke);
      invoke(event);
    }
    current = undefined;
  };
}

export function resistAbort(signal: AbortSignal, listener: EventListener): () => void {
  const opts: ResistantOptions = {once: true, signal: undefined, [resistantOption]: true};
  signal.addEventListener("abort", listener, opts);
  return () => signal.removeEventListener("abort", listener, opts);
}

// A composite follows the original sources directly, even through nested any().
type Dependent = {controller: AbortController; detach: () => void};
const dependents = new WeakMap<object, Set<Dependent>>();
const compositeSources = new WeakMap<object, Set<globalThis.AbortSignal>>();
const compositeAborted = new WeakMap<object, () => boolean>();
const baseAborted = Object.getOwnPropertyDescriptor(BaseSignal.prototype, "aborted")!.get!;

export function signalAborted(signal: globalThis.AbortSignal): boolean {
  return baseAborted.call(signal) || compositeAborted.get(signal)?.() === true;
}

// Retain the same signal identity as readable-stream and other bundled packages.
export class AbortController extends BaseController {
  #reason: unknown;
  readonly #dispatchAbort: (dispatch: () => void) => void;
  constructor() {
    super();
    dependents.set(this.signal, new Set());
    setTargetLimit(this.signal, 0);
    this.#dispatchAbort = trackAbortListeners(this.signal as unknown as globalThis.AbortSignal);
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
    // Lock all dependent states before a source listener can abort a second
    // source. Deliver the events only after the source has finished dispatch.
    const pending = [...dependents.get(this.signal)!];
    for (const {controller} of pending) controller.#reason = reason;
    for (const {detach} of pending) detach();
    try {
      this.#notify();
    } finally {
      for (const {controller} of pending) controller.#notify();
    }
  }

  #notify() {
    this.#dispatchAbort(() => super.abort());
  }
}

type Schedule = (callback:()=>void, delay:number) => {unref():unknown};

// AbortSignal.timeout is independently selectable by node:test. Capture
// the real provider once, and only use the virtual clock on explicit opt-in.
export function timeoutMethod(schedule:Schedule | undefined, mocked = false) {
  return function timeout(delay: number) {
    if (typeof delay !== "number") {
      throw Object.assign(new TypeError('The "delay" argument must be of type number. Received ' + received(delay)),
        {code: "ERR_INVALID_ARG_TYPE"});
    }
    if (!Number.isInteger(delay) || delay < 0 || delay > 0xffffffff) {
      const expected = Number.isInteger(delay) ? ">= 0 && <= 4294967295" : "an integer";
      throw Object.assign(new RangeError('The value of "delay" is out of range. It must be ' + expected + '. Received ' + delay),
        {code: "ERR_OUT_OF_RANGE"});
    }
    if (typeof schedule !== "function") {
      throw Object.assign(new Error("Timer provider unavailable"), {code: "ENOTSUP"});
    }
    const controller = new AbortController();
    schedule(() => {
      if (mocked) controller.abort();
      else controller.abort(new DOMException("The operation was aborted due to timeout","TimeoutError"));
    }, delay).unref();
    return controller.signal;
  };
}

export const AbortSignal = Object.assign(BaseSignal, {
  abort(reason?: unknown) {
    const controller = new AbortController();
    controller.abort(reason);
    return controller.signal;
  },
  timeout: timeoutMethod(globalThis.setTimeout),
  any(signals: Iterable<globalThis.AbortSignal>) {
    if (!signals || (typeof signals !== "object" && typeof signals !== "function") ||
        typeof signals[Symbol.iterator] !== "function") {
      throw Object.assign(new TypeError("signals cannot be converted to sequence."), {code: "ERR_INVALID_ARG_TYPE"});
    }
    // Convert the entire sequence before subscribing or choosing an already aborted source.
    const sources = new Set<globalThis.AbortSignal>();
    let index = 0;
    for (const signal of signals) {
      if (!(signal instanceof BaseSignal)) {
        throw Object.assign(new TypeError("signals[" + index + "] is not of type AbortSignal."), {code: "ERR_INVALID_ARG_TYPE"});
      }
      sources.add(signal);
      index++;
    }
    const controller = new AbortController();
    const roots = new Set<globalThis.AbortSignal>();
    for (const source of sources) {
      if (source.aborted) {
        controller.abort(source.reason);
        return controller.signal;
      }
      const nested = compositeSources.get(source);
      if (nested) for (const root of nested) roots.add(root);
      else roots.add(source);
    }
    // The package changes its internal flag when the event is dispatched.
    // Expose the already locked state during the earlier source callbacks.
    const result = controller.signal as unknown as globalThis.AbortSignal;
    const isAborted = () => result.reason !== undefined;
    compositeAborted.set(result, isAborted);
    Object.defineProperty(result, "aborted", {get: isAborted});
    compositeSources.set(result, roots);
    const remove: (() => void)[] = [];
    const detach = () => {
      compositeSources.delete(result);
      for (const cleanup of remove) cleanup();
      remove.length = 0;
    };
    const link = {controller, detach};
    for (const source of roots) {
      const group = dependents.get(source);
      if (group) {
        group.add(link);
        remove.push(() => group.delete(link));
        continue;
      }
      // A signal from the underlying package has no controller hook here.
      // Synthetic events leave its subscription intact.
      const follow = () => {
        if (!source.aborted) return;
        detach();
        controller.abort(source.reason);
      };
      const options: ResistantOptions = {[resistantOption]: true};
      source.addEventListener("abort", follow, options);
      remove.push(() => source.removeEventListener("abort", follow));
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
    resistAbort(signal, listener);
  });
  return {done,listener:listener!};
}

export async function aborted(signal:globalThis.AbortSignal,resource:object) {
  try {
    Reflect.get(BaseSignal.prototype, "aborted", signal);
  } catch {
    throw Object.assign(new TypeError("signal is not of type AbortSignal."),{code:"ERR_INVALID_ARG_TYPE"});
  }
  if(!resource || (typeof resource!=="object" && typeof resource!=="function")) {
    throw Object.assign(new TypeError('The "resource" argument must be of type object.'),{code:"ERR_INVALID_ARG_TYPE"});
  }
  if(signal.aborted) return;
  const ref=typeof WeakRef==="function" ? new WeakRef(resource) : undefined;
  const {done,listener}=waitForAbort(signal,ref);
  if(ref) watches?.register(resource,{signal:new WeakRef(signal),listener},ref);
  return done;
}
