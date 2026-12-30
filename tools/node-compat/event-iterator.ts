// Spec: docs/specs/node-compat.md
// Shared with readline in Worker realms without the native async_hooks provider.
import type {EventEmitter} from "node:events";
import {received} from "./argument-errors.ts";
import {resistAbort, resistantOption, rollbackUntrackedAbort, type ResistantOptions} from "./abort.ts";
import {invalidArg, watchAbort} from "./event-abort-listener.ts";

export type Emitter = EventEmitter | EventTarget;
type Listener = (...args: unknown[]) => void;
export type Name = string | symbol;
type Options = {signal?: AbortSignal; close?: Name[]};
type OnOptions = {
  signal?: AbortSignal;
  close?: Name[];
  highWaterMark?: number;
  highWatermark?: number;
  lowWaterMark?: number;
  lowWatermark?: number;
};

const WATERMARK_DATA = Symbol.for("nodejs.watermarkData");
// Inherit the realm's async iterator operations, including disposal through
// return(). Both events.on() and readline use this same queue.
const setPrototypeOf = Object.setPrototypeOf;
const asyncIteratorPrototype = Object.getPrototypeOf(Object.getPrototypeOf(async function* () {}).prototype);

export function abortError(signal: AbortSignal) {
  return Object.assign(new Error("The operation was aborted", {cause: signal.reason}), {
    name: "AbortError", code: "ABORT_ERR",
  });
}

// A throwing reason accessor must still settle the waiter and remove its
// event subscriptions. Keep the actual thrown value as the rejection.
function abortFailure(signal: AbortSignal) {
  try { return abortError(signal); }
  catch (error) { return error; }
}

function isEmitter(target: Emitter): target is EventEmitter {
  return typeof (target as EventEmitter).on === "function";
}

function listen(target: Emitter, name: Name, callback: Listener, once = false) {
  if (isEmitter(target)) {
    if (once) target.once(name, callback);
    else target.on(name, callback);
    return () => target.removeListener(name, callback);
  }
  if (typeof name !== "string") throw new TypeError("Expected string event name");
  const options: ResistantOptions | undefined = once ? {once: true, [resistantOption]: true} : undefined;
  target.addEventListener(name, callback, options);
  return () => target.removeEventListener(name, callback);
}

function outOfRange(message: string) {
  return Object.assign(new RangeError(message), {code: "ERR_OUT_OF_RANGE"});
}

function onceSignal(options: unknown): AbortSignal | undefined {
  if (typeof options !== "object" || options === null || Array.isArray(options)) {
    throw invalidArg(`The "options" argument must be of type object. Received ${received(options)}`);
  }
  const {signal} = options as Options;
  if (signal !== undefined && (typeof signal !== "object" || signal === null || !("aborted" in signal))) {
    throw invalidArg(`The "options.signal" property must be an instance of AbortSignal. Received ${received(signal)}`);
  }
  return signal;
}

function validateOnceTarget(target: unknown): asserts target is Emitter {
  const source = target as {on?:unknown;addEventListener?:unknown};
  if (typeof source.on !== "function" && typeof source.addEventListener !== "function") {
    throw invalidArg(`The "emitter" argument must be an instance of EventEmitter. Received ${received(target)}`);
  }
}

export async function once(target: Emitter, name: Name, options: Options = {}) {
  const signal = onceSignal(options);
  if (signal?.aborted) throw abortError(signal);
  return new Promise<unknown[]>((resolve, reject) => {
    validateOnceTarget(target);
    const off: (() => void)[] = [];
    let settled = false;
    let installing = false;
    function cleanup() {
      while (off.length) {
        const remove = off.pop()!;
        try {
          remove();
        } catch {
          // Preserve the first result and continue removing listeners.
        }
      }
    }
    function finish(result: {args: unknown[]} | {error: unknown} | {aborted: AbortSignal}) {
      if (settled) return;
      settled = true;
      if (!installing) cleanup();
      if ("args" in result) resolve(result.args);
      else reject("aborted" in result ? abortFailure(result.aborted) : result.error);
    }
    function register(add: () => () => void, rollback: () => void) {
      if (settled) return;
      installing = true;
      off.push(rollback);
      try {
        const remove = add();
        off[off.length - 1] = remove;
      } catch (error) {
        finish({error});
      } finally {
        installing = false;
        if (settled) cleanup();
      }
    }
    function registerEvent(event: Name, callback: Listener) {
      const rollback = isEmitter(target)
        ? () => target.removeListener(event, callback)
        : () => {
            if (typeof event === "string") target.removeEventListener(event, callback);
          };
      register(() => listen(target, event, callback, true), rollback);
    }
    try {
      // A synchronous subscription hook can abort before the signal listener is attached.
      registerEvent(name, (...args) => finish(installing && signal?.aborted
        ? {aborted: signal} : {args}));
      if (!settled && signal?.aborted) finish({aborted: signal});
      if (!settled && name !== "error" && isEmitter(target)) {
        registerEvent("error", error => finish(installing && signal?.aborted ? {aborted: signal} : {error}));
      }
      if (!settled && signal) {
        const onAbort = () => finish({aborted: signal});
        if (signal.aborted) onAbort();
        else {
          register(
            () => resistAbort(signal, onAbort),
            () => rollbackUntrackedAbort(signal, onAbort),
          );
          if (!settled && signal.aborted) onAbort();
        }
      }
    } catch (error) {
      finish({error});
    }
  });
}

function validateWatermark(value: number, name: string) {
  if (typeof value !== "number") {
    throw invalidArg(`The "options.${name}" property must be of type number. Received ${received(value)}`);
  }
  if (!Number.isSafeInteger(value) || value < 1) {
    const range = Number.isInteger(value) ? ">= 1 && <= 9007199254740991" : "an integer";
    const shown = Math.abs(value) > 2 ** 32 ? String(value).replace(/\B(?=(\d{3})+(?!\d))/g, "_") : String(value);
    throw outOfRange(`The value of "options.${name}" is out of range. It must be ${range}. Received ${shown}`);
  }
  return value;
}

function privateQueue<T>(
  target: Emitter,
  name: Name,
  options: OnOptions,
  mapper: (args: unknown[]) => T,
) {
  const signal = onceSignal(options);
  if (signal?.aborted) throw abortError(signal);
  const high = validateWatermark(options.highWaterMark ?? options.highWatermark ?? Number.MAX_SAFE_INTEGER, "highWaterMark");
  const low = validateWatermark(options.lowWaterMark ?? options.lowWatermark ?? 1, "lowWaterMark");
  validateOnceTarget(target);
  const off: (() => void)[] = [];
  const queue: T[] = [];
  type Result = IteratorResult<T, undefined>;
  const waiters: {resolve: (result: Result) => void; reject: (reason: unknown) => void}[] = [];
  let closed = false;
  let failure: unknown;
  let paused = false;
  let pauseGeneration = 0;
  const done: Result = {done: true, value: undefined};
  function finish(...reason: [] | [unknown]) {
    if (closed) return;
    closeQueue(...reason);
  }
  function closeQueue(...reason: [] | [unknown]) {
    closed = true;
    paused = false;
    if (reason.length) {
      // A pending next() rejects even when the error payload is undefined.
      const next = waiters.shift();
      if (next) next.reject(reason[0]);
      else failure = reason[0];
    }
    let cleanupFailed = false;
    let cleanupError: unknown;
    // The abort subscription is registered last and disposed before the
    // close, error and data listeners. Continue even if a remover throws.
    while (off.length) {
      const remove = off.pop()!;
      try {
        remove();
      } catch (error) {
        if (!cleanupFailed) {
          cleanupFailed = true;
          cleanupError = error;
        }
      }
    }
    for (const waiter of waiters.splice(0)) waiter.resolve(done);
    if (cleanupFailed) throw cleanupError;
  }
  function track(remove: () => void) {
    if (closed) remove();
    else off.push(remove);
  }
  function register(event: Name, callback: Listener) {
    if (closed) return;
    let remove: () => void;
    try {
      remove = listen(target, event, callback);
    } catch (error) {
      try {
        if (isEmitter(target)) target.removeListener(event, callback);
        else if (typeof event === "string") target.removeEventListener(event, callback);
      } catch {
        // Preserve the registration error even if removal throws.
      }
      throw error;
    }
    track(remove);
  }
  try {
    register(name, (...args) => {
      if (closed) return;
      const value = mapper(args);
      if (closed) return;
      const next = waiters.shift();
      if (next) next.resolve({done: false, value});
      else {
        queue.push(value);
        if (!paused && queue.length > high) {
          pauseGeneration++;
          paused = true;
          (target as Emitter & {pause(): void}).pause();
        }
      }
    });
    if (!closed && name !== "error" && isEmitter(target)) register("error", error => finish(error));
    const close = options.close;
    if (close?.length) {
      for (let index = 0; !closed && index < close.length; index++) {
        register(close[index]!, () => finish());
      }
    }
    if (signal && !closed) {
      const onAbort = () => { if (!closed) finish(abortFailure(signal)); };
      // Preserve addAbortListener's microtask for a newListener abort.
      // A custom signal may also transition before its add delegates.
      if (signal.aborted) queueMicrotask(onAbort);
      else {
        track(watchAbort(signal, onAbort));
        if (!closed && signal.aborted) onAbort();
      }
    }
  } catch (error) {
    try {
      finish();
    } catch {
      // Preserve the original failure after attempting all remaining removals.
    }
    throw error;
  }
  const iterator: AsyncIterableIterator<T> = {
    [Symbol.asyncIterator]() { return this; },
    next(): Promise<Result> {
      if (queue.length) {
        const value = queue.shift()!;
        if (paused && queue.length < low) {
          const current = pauseGeneration;
          paused = false;
          // Already queued events survive close. Draining them must not
          // resume a closed source (readline rejects that operation).
          if (!closed) {
            try {
              const resume = (target as Emitter & {resume(): void}).resume;
              if (!closed && current === pauseGeneration) Reflect.apply(resume, target, []);
            } catch (error) {
              // A getter or callback can synchronously close or pause again.
              if (!closed && current === pauseGeneration) paused = true;
              throw error;
            }
          }
        }
        return Promise.resolve<Result>({done: false, value});
      }
      // A queued error is replayed only when truthy. A pending next()
      // instead rejects immediately with the exact payload, even undefined.
      if (failure) {
        const error = failure;
        failure = undefined;
        return Promise.reject(error);
      }
      if (closed) return Promise.resolve<Result>(done);
      return new Promise<Result>((resolve, reject) => waiters.push({resolve, reject}));
    },
    async return(): Promise<Result> {
      finish();
      return done;
    },
  };
  Object.defineProperty(iterator, WATERMARK_DATA, {value: {
    get size() { return queue.length; },
    get low() { return low; },
    get high() { return high; },
    get isPaused() { return paused; },
  }});
  // Node reports the error through next(). throw itself returns undefined,
  // unlike the Promise-returning method in TypeScript's AsyncIterator.
  Object.defineProperty(iterator, "throw", {configurable:true,writable:true,enumerable:true,value(error:unknown){
    if (!(error instanceof Error)) {
      throw invalidArg(`The "EventEmitter.AsyncIterator" property must be an instance of Error. Received ${received(error)}`);
    }
    closeQueue(error);
  }});
  setPrototypeOf(iterator, asyncIteratorPrototype);
  return iterator;
}

export function on(target: Emitter, name: Name, options: OnOptions = {}) {
  return privateQueue<unknown[]>(target, name, options, (args) => args);
}

export function onLine(target: EventEmitter) {
  return privateQueue(target, "line", {close: ["close"], highWaterMark: 1024}, args => String(args[0]));
}
