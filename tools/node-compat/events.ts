// Spec: docs/specs/node-compat.md
import {EventEmitter} from "node:events";

import {eventTargetSnapshots} from "./message-events.ts";
import {received} from "./argument-errors.ts";
import {setTargetLimit, targetLimit} from "./event-target-limits.ts";
import {resistAbort} from "./abort.ts";

type Emitter = EventEmitter | EventTarget;
type Listener = (...args: unknown[]) => void;
type Name = string | symbol;
type Options = {signal?: AbortSignal; close?: Name[]};

export function abortError(signal: AbortSignal) {
  return Object.assign(new Error("The operation was aborted", {cause: signal.reason}), {
    name: "AbortError", code: "ABORT_ERR",
  });
}

function listen(target: Emitter, name: Name, callback: Listener) {
  if ("on" in target) {
    target.on(name, callback);
    return () => target.removeListener(name, callback);
  }
  if (typeof name !== "string") throw new TypeError("Expected string event name");
  target.addEventListener(name, callback);
  return () => target.removeEventListener(name, callback);
}

export function addAbortListener(signal: AbortSignal, listener: () => void) {
  if (signal.aborted) queueMicrotask(listener);
  else signal.addEventListener("abort", listener, {once: true});
  return {[Symbol.dispose]() { signal.removeEventListener("abort", listener); }};
}

function invalidArg(message: string) {
  return Object.assign(new TypeError(message), {code: "ERR_INVALID_ARG_TYPE"});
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
    function cleanup() { for (const remove of off) remove(); }
    function fail(error: unknown) { cleanup(); reject(error); }
    off.push(listen(target, name, (...args) => { cleanup(); resolve(args); }));
    if (name !== "error" && "on" in target) off.push(listen(target, "error", fail));
    if (signal) off.push(resistAbort(signal, () => fail(abortError(signal))));
  });
}

export function on(target: Emitter, name: Name, {signal, close = []}: Options = {}) {
  if (signal?.aborted) throw abortError(signal);
  const off: (() => void)[] = [];
  const queue: unknown[][] = [];
  type Result = IteratorResult<unknown[], undefined>;
  const waiters: {resolve: (result: Result) => void; reject: (reason: unknown) => void}[] = [];
  let closed = false;
  let failure: unknown;
  const done: Result = {done: true, value: undefined};
  function finish(error?: unknown) {
    if (closed) return;
    closed = true;
    for (const remove of off) remove();
    if (error !== undefined) {
      const next = waiters.shift();
      if (next) next.reject(error);
      else failure = error;
    }
    for (const waiter of waiters.splice(0)) waiter.resolve(done);
  }
  off.push(listen(target, name, (...args) => {
    const next = waiters.shift();
    if (next) next.resolve({done: false, value: args});
    else queue.push(args);
  }));
  if (name !== "error" && "on" in target) off.push(listen(target, "error", finish));
  if (signal) off.push(listen(signal, "abort", () => finish(abortError(signal))));
  for (const event of close) off.push(listen(target, event, () => finish()));
  return {
    [Symbol.asyncIterator]() { return this; },
    async next(): Promise<Result> {
      const value = queue.shift();
      if (value) return {done: false, value};
      if (failure !== undefined) {
        const error = failure;
        failure = undefined;
        throw error;
      }
      if (closed) return done;
      return new Promise((resolve, reject) => waiters.push({resolve, reject}));
    },
    async return(): Promise<Result> {
      queue.length = 0;
      finish();
      return done;
    },
    async throw(error: Error): Promise<Result> {
      finish(error);
      throw error;
    },
  };
}

export function getEventListeners(emitter: Emitter, eventName: Name) {
  const source = emitter as EventEmitter;
  if (typeof source.listeners === "function") return source.listeners(eventName);
  const snapshot = eventTargetSnapshots(emitter, String(eventName));
  if (snapshot) return snapshot;
  throw invalidTarget("emitter", emitter);
}
function invalidTarget(name: string, value: unknown) {
  return Object.assign(new TypeError(
    `The "${name}" argument must be an instance of EventEmitter or EventTarget. Received ${received(value)}`),
    {code: "ERR_INVALID_ARG_TYPE"});
}
function validateMaxListeners(count: unknown) {
  if (typeof count !== "number") {
    throw Object.assign(new TypeError(
      `The "setMaxListeners" argument must be of type number. Received ${received(count)}`),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
  if (!(count >= 0)) {
    throw Object.assign(new RangeError(
      `The value of "setMaxListeners" is out of range. It must be >= 0. Received ${String(count)}`),
      {code: "ERR_OUT_OF_RANGE"});
  }
}
export function getMaxListeners(target: Emitter) {
  if (typeof (target as EventEmitter | null)?.getMaxListeners === "function")
    return EventEmitter.prototype.getMaxListeners.call(target);
  const value=targetLimit(target);
  if (value === undefined) throw invalidTarget("emitter", target);
  return value;
}
export function setMaxListeners(count = EventEmitter.defaultMaxListeners, ...targets: Emitter[]) {
  validateMaxListeners(count);
  if (!targets.length) {
    EventEmitter.defaultMaxListeners = count;
    return;
  }
  for (const target of targets) {
    if (targetLimit(target) !== undefined) setTargetLimit(target, count);
    else if (typeof (target as EventEmitter).setMaxListeners === "function") (target as EventEmitter).setMaxListeners(count);
    else throw invalidTarget("eventTargets", target);
  }
}

import {AsyncResource} from "./async-hooks.cjs";

export class EventEmitterAsyncResource extends EventEmitter {
  readonly #asyncResource: InstanceType<typeof AsyncResource>;
  static #resourceOf(value:EventEmitterAsyncResource) {
    if (!value || typeof value !== "object" || !(#asyncResource in value)) {
      const error = new TypeError("Cannot read private member #asyncResource from an object whose class did not declare it");
      // Preserve the actual SpiderMonkey frame names and script locations.
      if (error.stack) error.stack = error.stack.replace(/^([^@\n]*)@(.+?:\d+:\d+)$/gm,
        (_frame:string,name:string,location:string)=>"    at "+(name ? name+" ("+location+")" : location));
      throw error;
    }
    return value.#asyncResource;
  }
  get asyncResource() { return EventEmitterAsyncResource.#resourceOf(this); }
  constructor(options: string | {name?:string; captureRejections?:boolean; triggerAsyncId?:number; requireManualDestroy?:boolean} = {}) {
    const settings = typeof options === "string" ? {name:options} : options;
    super(settings);
    const name = settings.name ?? (new.target === EventEmitterAsyncResource ? undefined : new.target.name);
    if (typeof name !== "string") {
      throw Object.assign(new TypeError("options.name must be a string"), {code:"ERR_INVALID_ARG_TYPE"});
    }
    this.#asyncResource = new AsyncResource(name,settings);
    Object.defineProperty(this.asyncResource,"eventEmitter",{value:this});
  }
  override emit(name: string | symbol, ...args: unknown[]): boolean {
    return EventEmitterAsyncResource.#resourceOf(this).runInAsyncScope(super.emit,this,name,...args);
  }
  emitDestroy() { EventEmitterAsyncResource.#resourceOf(this).emitDestroy(); }
  get asyncId() { return EventEmitterAsyncResource.#resourceOf(this).asyncId(); }
  get triggerAsyncId() { return EventEmitterAsyncResource.#resourceOf(this).triggerAsyncId(); }
}
