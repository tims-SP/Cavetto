// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";
import type {AsyncLocalStorage} from "node:async_hooks";

type Name = string | symbol;
type Listener = (message: unknown, name: Name) => void;
type Store = AsyncLocalStorage<unknown>;
type Transform = (message: unknown) => unknown;
type Callback = (...args: unknown[]) => unknown;
type Context = {result?: unknown; error?: unknown};

function invalid(message: string) {
  const error = new TypeError(message) as TypeError & {code: string};
  error.code = "ERR_INVALID_ARG_TYPE";
  Object.defineProperty(error, "toString", {
    value() { return `TypeError [ERR_INVALID_ARG_TYPE]: ${this.message}`; },
    configurable: true,
    writable: true,
  });
  return error;
}

export class Channel {
  readonly name: Name;
  #listeners: Listener[] = [];
  #stores = new Map<Store, Transform>();
  _index: number | undefined = undefined;

  constructor(name: Name) {
    if (typeof name !== "string" && typeof name !== "symbol") {
      throw invalid('The "channel" argument must be one of type string or symbol. Received ' + received(name));
    }
    this.name = name;
  }

  get hasSubscribers() { return this.#listeners.length > 0 || this.#stores.size > 0; }

  subscribe(listener: Listener) {
    if (typeof listener !== "function") {
      throw invalid('The "subscription" argument must be of type function. Received ' + received(listener));
    }
    this.#listeners.push(listener);
    active.add(this);
  }

  unsubscribe(listener: Listener) {
    const index = this.#listeners.indexOf(listener);
    if (index < 0) return false;
    this.#listeners.splice(index, 1);
    if (!this.hasSubscribers) active.delete(this);
    return true;
  }

  publish(message: unknown) {
    for (const listener of [...this.#listeners]) {
      try {
        listener(message, this.name);
      } catch (error) {
        process.nextTick(() => { throw error; });
      }
    }
  }

  bindStore(store: Store, transform: Transform = message => message) {
    this.#stores.set(store, transform);
    active.add(this);
  }

  unbindStore(store: Store) {
    const removed = this.#stores.delete(store);
    if (!this.hasSubscribers) active.delete(this);
    return removed;
  }

  runStores<T>(message: unknown, fn: (...args: unknown[]) => T, receiver?: unknown, ...args: unknown[]): T {
    // The last registered store is the outermost context. A failed
    // transform leaves its previous context in place while the rest run.
    const entries = [...this.#stores.entries()].reverse();
    const run = (index: number): T => {
      const entry = entries[index];
      if (!entry) {
        this.publish(message);
        return Reflect.apply(fn, receiver, args);
      }
      const [store, transform] = entry;
      let value: unknown;
      try {
        value = transform(message);
      } catch (error) {
        process.nextTick(() => { throw error; });
        return run(index + 1);
      }
      return store.run(value, run, index + 1);
    };
    return run(0);
  }
}

const channels = new Map<Name, WeakRef<Channel>>();
// Preserve subscribed channels even if the producer and the subscriber only
// retain the name. Empty channels may be collected without losing any listener.
const active = new Set<Channel>();

const cleanup = new FinalizationRegistry<Name>(name => {
  if (!channels.get(name)?.deref()) channels.delete(name);
});

export function channel(name: Name) {
  const previous = channels.get(name)?.deref();
  if (previous) return previous;
  const created = new Channel(name);
  channels.set(name, new WeakRef(created));
  cleanup.register(created, name);
  return created;
}

export function hasSubscribers(name: Name) { return channels.get(name)?.deref()?.hasSubscribers ?? false; }
export function subscribe(name: Name, listener: Listener) {
  channel(name).subscribe(listener);
}
export function unsubscribe(name: Name, listener: Listener) {
  const target = channels.get(name)?.deref();
  if (!target) return false;
  return target.unsubscribe(listener);
}

const stages = ["start", "end", "asyncStart", "asyncEnd", "error"] as const;
type Stage = typeof stages[number];
type Handlers = Partial<Record<Stage, Listener>>;

function checkChannel(value: unknown, stage: Stage) {
  if (value == null) throw new TypeError("Cannot convert undefined or null to object");
  if (!(value instanceof Channel)) {
    throw invalid('The "nameOrChannels.' + stage + '" property must be an instance of Channel. Received ' + received(value));
  }
  return value;
}

export class TracingChannel {
  readonly start: Channel;
  readonly end: Channel;
  readonly asyncStart: Channel;
  readonly asyncEnd: Channel;
  readonly error: Channel;

  constructor(name: string | Record<Stage, Channel>) {
    if (typeof name === "string") {
      const get = (stage: Stage) => channel(`tracing:${name}:${stage}`);
      this.start = get("start");
      this.end = get("end");
      this.asyncStart = get("asyncStart");
      this.asyncEnd = get("asyncEnd");
      this.error = get("error");
      return;
    }
    if (typeof name !== "object" || name === null) {
      throw invalid('The "nameOrChannels" argument must be of type string or an instance of TracingChannel or Object. Received ' + received(name));
    }
    this.start = checkChannel(name.start, "start");
    this.end = checkChannel(name.end, "end");
    this.asyncStart = checkChannel(name.asyncStart, "asyncStart");
    this.asyncEnd = checkChannel(name.asyncEnd, "asyncEnd");
    this.error = checkChannel(name.error, "error");
  }

  get hasSubscribers() { return stages.some(key => this[key].hasSubscribers); }

  subscribe(listeners: Handlers) {
    for (const key of stages) {
      const handler = listeners[key];
      if (handler) this[key].subscribe(handler);
    }
  }

  unsubscribe(listeners: Handlers) {
    let removed = true;
    for (const key of stages) {
      const handler = listeners[key];
      if (handler && !this[key].unsubscribe(handler)) removed = false;
    }
    return removed;
  }

  #call<T>(fn: () => T, context: Context): T {
    return this.start.runStores(context, () => {
      try { return fn(); }
      catch (error) {
        context.error = error;
        this.error.publish(context);
        throw error;
      } finally {
        this.end.publish(context);
      }
    });
  }

  traceSync(fn: Callback, context: Context = Object.create(null), receiver?: unknown, ...args: unknown[]) {
    if (!this.hasSubscribers) return Reflect.apply(fn, receiver, args);
    return this.#call(() => {
      const result = Reflect.apply(fn, receiver, args);
      context.result = result;
      return result;
    }, context);
  }

  tracePromise(fn: Callback, context: Context = Object.create(null), receiver?: unknown, ...args: unknown[]) {
    if (!this.hasSubscribers) return Reflect.apply(fn, receiver, args);
    const settle = () => {
      this.asyncStart.publish(context);
      this.asyncEnd.publish(context);
    };
    return this.#call(() => {
      const value = Reflect.apply(fn, receiver, args);
      const promise = value instanceof Promise ? value : Promise.resolve(value);
      return Promise.prototype.then.call(promise, (result: unknown) => {
        context.result = result;
        settle();
        return result;
      }, (error: unknown) => {
        context.error = error;
        this.error.publish(context);
        settle();
        throw error;
      });
    }, context);
  }

  traceCallback(fn: Callback, position = -1, context: Context = Object.create(null), receiver?: unknown, ...args: unknown[]) {
    if (!this.hasSubscribers) return Reflect.apply(fn, receiver, args);
    const index = position < 0 ? args.length + position : position;
    const callback = args[index];
    if (typeof callback !== "function") {
      throw invalid('The "callback" argument must be of type function. Received ' + received(callback));
    }
    const trace = this;
    args[index] = function(this: unknown, ...received: unknown[]) {
      if (received[0]) {
        context.error = received[0];
        trace.error.publish(context);
      } else {
        context.result = received[1];
      }
      trace.asyncStart.runStores(context, () => {
        try { return Reflect.apply(callback, this, received); }
        finally { trace.asyncEnd.publish(context); }
      });
    };
    return this.#call(() => Reflect.apply(fn, receiver, args), context);
  }
}

export function tracingChannel(name: string | Record<Stage, Channel>) { return new TracingChannel(name); }
