// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";
import {checkTargetLimit, setTargetLimit} from "./event-target-limits.ts";
import {AbortController as BaseController, AbortSignal as BaseSignal} from "abort-controller";

export const resistantOption = Symbol("resistant");
export type ResistantOptions = AddEventListenerOptions & {[resistantOption]?: boolean};

// Keep EventTarget listener introspection in sync with once/removal semantics.
type Handler = EventListenerOrEventListenerObject;
type Registrations = Map<Handler, Map<boolean, EventListener>>;
const registrations = new WeakMap<EventTarget, {
  entries: Registrations;
  rollback: (listener: EventListener, invoke: EventListener) => void;
}>();
type Attempt = {entries: Registrations; listener: EventListener; invoke?: EventListener};
// Registration is synchronous. An override may copy the options, recursively
// register another callback, or replace the slot before throwing.
let registering: Attempt | undefined;
function trackAbortListeners(signal: EventTarget) {
  const add = signal.addEventListener.bind(signal);
  const remove = signal.removeEventListener.bind(signal);
  const entries: Registrations = new Map();
  registrations.set(signal, {
    entries,
    rollback(listener, invoke) {
      if (entries.get(listener)?.get(false) !== invoke) return;
      remove("abort", invoke, false);
      forget(listener, false);
    },
  });
  const ordered = new Map<EventListener, Handler>();
  let sequence = 0;
  const frames = new WeakMap<Event, {limit: number; stopped: boolean}>();
  const cleanups = new Map<EventListener, Set<() => void>>();
  function forget(fn: Handler, capture: boolean) {
    const variants = entries.get(fn);
    const entry = variants?.get(capture);
    if (entry && variants?.delete(capture)) {
      ordered.delete(entry);
      const releases = cleanups.get(entry);
      cleanups.delete(entry);
      if (!variants.size) entries.delete(fn);
      if (releases) for (const release of releases) release();
    }
  }
  // The shim creates a distinct wrapper for each dispatch, including nested ones.
  add("abort", (event: Event) => {
    const frame = {limit: sequence, stopped: false};
    frames.set(event, frame);
    // Let the shim keep walking its list and applying each passive flag.
    // The per-dispatch gate skips ordinary listeners without using up once.
    const stopPropagation = event.stopPropagation;
    Object.defineProperty(event, "stopImmediatePropagation", {
      configurable: true,
      writable: true,
      value(this: Event) {
        const active = frames.get(this);
        if (active) active.stopped = true;
        stopPropagation.call(this);
      },
    });
  });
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
      const registered = ++sequence;
      const invoke = function(this: EventTarget, event: Event) {
        const frame = frames.get(event);
        if (frame && (registered > frame.limit || (frame.stopped && !isResistant))) return;
        // The base dispatcher may have retained a listener removed by an earlier callback.
        if (entries.get(fn)?.get(capture) !== invoke) return;
        if (once) {
          remove(type, invoke, capture);
          forget(fn, capture);
        }
        if (typeof fn === "function") fn.call(this, event);
        else fn.handleEvent(event);
      };
      try {
        add(type, invoke, {capture, passive});
      } catch (error) {
        release?.();
        throw error;
      }
      bound = invoke;
      if (release) cleanups.set(invoke, new Set([release]));
      group.set(capture, invoke);
      entries.set(fn, group);
      ordered.set(invoke, fn);
      if (registering && registering.entries === entries &&
          registering.listener === fn && !capture) {
        registering.invoke ??= invoke;
      }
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
}

export function rollbackUntrackedAbort(signal: AbortSignal, listener: EventListener): void {
  if (!registrations.has(signal)) signal.removeEventListener("abort", listener);
}

export function resistAbort(signal: AbortSignal, listener: EventListener): () => void {
  return registerAbort(signal, listener).remove;
}

function registerAbort(signal: AbortSignal, listener: EventListener) {
  const opts = {__proto__: null, once: true, capture: false, [resistantOption]: true};
  const registered = registrations.get(signal);
  const previous = registering;
  const attempt: Attempt | undefined = registered && !registered.entries.get(listener)?.has(false)
    ? {entries: registered.entries, listener} : undefined;
  registering = attempt;
  const remove = () => signal.removeEventListener("abort", listener, opts);
  try {
    signal.addEventListener("abort", listener, opts);
  } catch (error) {
    // Roll back only the invocation created by this registration attempt.
    if (attempt?.invoke) {
      try { registered?.rollback(listener, attempt.invoke); } catch { /* Preserve the registration error. */ }
    }
    throw error;
  } finally {
    registering = previous;
  }
  return {remove, invoke: attempt?.invoke};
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
  constructor() {
    super();
    dependents.set(this.signal, new Set());
    setTargetLimit(this.signal, 0);
    trackAbortListeners(this.signal as unknown as globalThis.AbortSignal);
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
    super.abort();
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

type Watch = {
  signal: WeakRef<globalThis.AbortSignal>;
  listener: WeakRef<EventListener>;
  invoke?: WeakRef<EventListener>;
};
const baseRemoveAbort = BaseSignal.prototype.removeEventListener;
const watches = typeof FinalizationRegistry === "function" ?
  new FinalizationRegistry<Watch>(watch => {
    const signal = watch.signal.deref();
    const listener = watch.listener.deref();
    if (!signal || !listener) return;
    if (watch.invoke) {
      const invoke = watch.invoke.deref();
      if (invoke) registrations.get(signal)?.rollback(listener, invoke);
    } else {
      Reflect.apply(baseRemoveAbort, signal, ["abort", listener, false]);
    }
  }) : undefined;

// Each call owns a distinct listener whose closure has no signal or resource.
function abortWaiter(ref: WeakRef<object> | undefined, resolve: () => void) {
  let fired = false;
  const listener: EventListener = () => {
    fired = true;
    if (ref) watches?.unregister(ref);
    if (!ref || ref.deref() !== undefined) resolve();
  };
  return {listener, fired: () => fired};
}

function waitForAbort(signal: globalThis.AbortSignal, resource: object, ref: WeakRef<object> | undefined) {
  return new Promise<void>(resolve => {
    const {listener, fired} = abortWaiter(ref, resolve);
    const registered = registrations.get(signal);
    let invoke: EventListener | undefined;
    try {
      invoke = registerAbort(signal, listener).invoke;
    } catch (error) {
      if (!registered) {
        try { Reflect.apply(baseRemoveAbort, signal, ["abort", listener, false]); } catch { /* Preserve the registration error. */ }
      }
      throw error;
    }
    if (fired()) {
      // An override may invoke before or after installing the listener.
      if (registered) {
        if (invoke) registered.rollback(listener, invoke);
      } else {
        Reflect.apply(baseRemoveAbort, signal, ["abort", listener, false]);
      }
      return;
    }
    if (!ref || !watches) return;
    if (registered && (!invoke || registered.entries.get(listener)?.get(false) !== invoke)) return;
    const watch: Watch = {signal: new WeakRef(signal), listener: new WeakRef(listener)};
    if (invoke) watch.invoke = new WeakRef(invoke);
    watches.register(resource, watch, ref);
  });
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
  return waitForAbort(signal, resource, ref);
}
