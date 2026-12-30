import {TimerDeadlines} from "./timer-deadlines.ts";
// Isolated child threads do not install the main realm's async context
// provider. The schedule, independent of any AsyncResource, owns liveness.
declare const __CAVETTO_CHILD__: boolean;
type ResourceClass = typeof import("./async-hooks.cjs").AsyncResource;
const AsyncResource: ResourceClass | undefined =
  typeof __CAVETTO_CHILD__ !== "undefined" && __CAVETTO_CHILD__
    ? undefined : require("./async-hooks.cjs").AsyncResource;
const apply = Reflect.apply;

export type TimerOperation = "timer" | "immediate" | "clear" | "timer_ref";
type Control = {
  (op: TimerOperation, ...args: (number | boolean)[]): boolean;
  (op: "now"): number;
};
type Callback = (...args: unknown[]) => void;

export function createTimers(rpc: Control, allocate: () => number, ordered = false) {
  let warnedNegative = false;
  let warnedNaN = false;
  function coerceDelay(value: number) {
    const ms = +value;
    if (Number.isNaN(ms)) {
      if (!warnedNaN) {
        warnedNaN = true;
        process.emitWarning(`${ms} is not a number.\nTimeout duration was set to 1.`, "TimeoutNaNWarning");
      }
    } else if (ms < 0) {
      if (!warnedNegative) {
        warnedNegative = true;
        process.emitWarning(`${ms} is a negative number.\nTimeout duration was set to 1.`, "TimeoutNegativeWarning");
      }
    } else if (ms > 2147483647) {
      process.emitWarning(`${ms} does not fit into a 32-bit signed integer.\nTimeout duration was set to 1.`, "TimeoutOverflowWarning");
    }
    return ms >= 1 && ms <= 2147483647 ? ms : 1;
  }
  // Active refresh preserves the public id. Replacement schedules always
  // get fresh ids so stale native events cannot fire them.
  const handles = new Map<number, Handle>();
  const knownTimersById = new Map<number, WeakRef<Timeout>>();
  const timerFinalizer = new FinalizationRegistry<number>((id) => {
    if (knownTimersById.get(id)?.deref() === undefined) knownTimersById.delete(id);
  });
  const schedules = new Map<number, (early?: boolean) => Generator<void>>();
  const deadlines = new TimerDeadlines();
  const firing = new Map<number, Handle>();
  const executing = new WeakSet<InstanceType<ResourceClass>>();
  abstract class Handle {
    #id = allocate();
    #schedule = this.#id;
    #expired = false;
    #registeredId: number | undefined;
    #referenced = true;
    #closed = false;
    #resource: InstanceType<ResourceClass> | undefined;
    readonly #callback: Callback;
    readonly #args: unknown[];
    #delay: number;
    #duration: number;
    #repeat: boolean;
    readonly #immediate: boolean;
    declare _repeat: number | null;
    abstract [Symbol.dispose](): void;

    constructor(fn: Callback, delay: number, repeat: boolean, args: unknown[], immediate: boolean) {
      this.#callback = fn;
      this.#duration = delay;
      this.#delay = Math.trunc(delay);
      this.#repeat = repeat;
      this.#args = args;
      this.#immediate = immediate;
      if (!immediate) this._repeat = repeat ? delay : null;
      this.#start();
    }

    #start() {
      const handle = this;
      const id = this.#schedule;
      const due = this.#immediate || ordered ? 0 : rpc("now") + this.#delay;
      const admitted = this.#immediate
        ? rpc("immediate", id)
        : rpc("timer", id, this.#delay, this.#repeat);
      if (!admitted) throw Object.assign(new Error("timer budget exceeded"), {code: "ENOBUFS"});
      let resource: InstanceType<ResourceClass> | undefined;
      try {
        if (AsyncResource) resource = new AsyncResource(this.#immediate ? "Immediate" : "Timeout");
      } catch (error) {
        rpc("clear", id);
        throw error;
      }
      // An init hook can close or refresh an existing handle synchronously.
      // Only publish the resource if this schedule still owns the handle.
      if (this.#closed || this.#schedule !== id) {
        rpc("clear", id);
        resource?.emitDestroy();
        return;
      }
      this.#resource = resource;
      if (!this.#referenced) rpc("timer_ref", id, false);
      handles.set(this.#id, this);
      if (this.#immediate || ordered) {
        schedules.set(id, function* () { yield* handle.#fire(); });
        return;
      }
      deadlines.add(id, due);
      let first = true;
      let skipNext = false;
      schedules.set(id, function* (early = false) {
        if (skipNext) { skipNext = false; return; }
        if (first) {
          // Tokio can deliver a later deadline first. A callback may clear or
          // refresh this handle, so recheck its original ID after every call.
          if (!early) {
            while (schedules.has(id)) {
              const prior = deadlines.first();
              if (prior === undefined || prior === id) break;
              yield* schedules.get(prior)!(true);
            }
          }
          if (!schedules.has(id)) return;
          deadlines.remove(id);
          first = false;
        }
        if (early) {
          // The next native interval notification belongs to this first tick.
          if (handle.#repeat) skipNext = true;
          else rpc("clear", id);
        }
        yield* handle.#fire();
      });
    }

    #remove() {
      handles.delete(this.#id);
      schedules.delete(this.#schedule);
      deadlines.remove(this.#schedule);
      if (this.#immediate) this.#referenced = false;
      this.#resource = undefined;
    }

    *#fire() {
      const resource = this.#resource;
      if (!schedules.has(this.#schedule)) return;
      if (!this.#repeat) {
        this.#remove();
        if (!this.#immediate) firing.set(this.#id, this);
      }
      const outermost = resource !== undefined && !executing.has(resource);
      if (outermost) executing.add(resource);
      try {
        if (resource) resource.runInAsyncScope(this.#callback, this, ...this.#args);
        else apply(this.#callback, this, this.#args);
      } finally {
        firing.delete(this.#id);
        try {
          if (!this.#repeat && !this.#immediate && !this.#closed && !schedules.has(this.#schedule)) {
            // User code can replace _repeat with a getter that closes or
            // reschedules this handle. Neither action may be overwritten.
            const prior = this.#schedule;
            const repeat = this._repeat;
            const duration = typeof repeat === "number" && repeat > 0 ? coerceDelay(repeat) : undefined;
            if (!this.#closed && this.#schedule === prior && !schedules.has(prior)) {
              if (duration !== undefined) {
                this.#duration = duration;
                this.#delay = Math.trunc(duration);
                this.#repeat = true;
                this.#schedule = allocate();
                this.#start();
              } else {
                this.#expired = true;
                if (this.#registeredId === this.#id && knownTimersById.get(this.#id)?.deref() === this) {
                  knownTimersById.delete(this.#id);
                  timerFinalizer.unregister(this);
                }
              }
            }
          }
        } finally {
          if (outermost) {
            executing.delete(resource);
            if (this.#resource !== resource) resource.emitDestroy();
          }
        }
      }
      yield;
    }

    #reference(value: boolean) {
      const active = schedules.has(this.#schedule);
      if (this.#immediate && !active) return this;
      if (active && this.#referenced !== value) rpc("timer_ref", this.#schedule, value);
      this.#referenced = value;
      return this;
    }
    ref() { return this.#reference(true); }
    unref() { return this instanceof Handle ? this.#reference(false) : this; }
    get _idleTimeout() { return this.#duration; }
    get _destroyed() { return this.#closed || (!schedules.has(this.#schedule) && !firing.has(this.#id)); }
    hasRef() { return this.#referenced; }
    activeName() {
      if (!this.#referenced || this.#closed) return undefined;
      return this.#immediate ? "Immediate" : "Timeout";
    }
    refresh() {
      if (this.#closed || this.#immediate) return this;
      const prior = this.#schedule;
      this.#cancel();
      // A destroy hook may have already closed or replaced the timer.
      if (this.#closed || this.#schedule !== prior) return this;
      this.#schedule = allocate();
      if (this.#expired) {
        this.#expired = false;
        this.#id = this.#schedule;
      }
      this.#start();
      return this;
    }

    #cancel() {
      const resource = this.#resource;
      if (schedules.has(this.#schedule)) {
        this.#remove();
        rpc("clear", this.#schedule);
        if (resource && !executing.has(resource)) resource.emitDestroy();
      }
    }

    close() {
      const reset = !this.#immediate && !this.#closed && (schedules.has(this.#schedule) || firing.has(this.#id));
      this.#closed = true;
      if (this.#registeredId !== undefined) {
        if (knownTimersById.get(this.#registeredId)?.deref() === this) {
          knownTimersById.delete(this.#registeredId);
        }
        timerFinalizer.unregister(this);
      }
      this.#cancel();
      if (reset) this.#duration = -1;
      return this;
    }

    [Symbol.toPrimitive]() {
      if (this instanceof Timeout && !this.#closed && this.#registeredId === undefined) {
        this.#registeredId = this.#id;
        knownTimersById.set(this.#id, new WeakRef(this));
        timerFinalizer.register(this, this.#id, this);
      }
      return this.#id;
    }
  }

  const closeHandle = Handle.prototype.close;
  class Timeout extends Handle {
    [Symbol.dispose]() { clear(this); }
  }
  class Immediate extends Handle {
    [Symbol.dispose]() { clear(this, true); }
  }
  Object.defineProperty(Timeout.prototype, Symbol.dispose, {enumerable: true});
  Object.defineProperty(Immediate.prototype, Symbol.dispose, {enumerable: true});
  Object.defineProperty(Timeout, "name", {value: "Timeout"});
  Object.defineProperty(Immediate, "name", {value: "Immediate"});

  function timer(fn: Callback, ms = 1, repeat = false, args: unknown[] = [], immediate = false) {
    if (typeof fn !== "function") {
      throw Object.assign(new TypeError("callback must be a function"), {code: "ERR_INVALID_ARG_TYPE"});
    }
    const delay = coerceDelay(ms);
    return immediate
      ? new Immediate(fn, delay, repeat, args, true)
      : new Timeout(fn, delay, repeat, args, false);
  }

  function clear(value: unknown, immediate = false) {
    if (immediate) {
      if (value instanceof Immediate) apply(closeHandle, value, []);
      return;
    }
    if (value instanceof Timeout) apply(closeHandle, value, []);
    else if (typeof value === "number" || typeof value === "string") {
      const id = +value;
      if (typeof value === "string" && String(id) !== value) return;
      const handle = knownTimersById.get(id)?.deref();
      if (handle) apply(closeHandle, handle, []);
    }
  }

  function activeTimers(internal: WeakSet<object>) {
    const active = [];
    for (const handle of new Set([...handles.values(), ...firing.values()])) {
      if (internal.has(handle)) continue;
      const name = handle.activeName();
      if (name) active.push(name);
    }
    return active;
  }
  function* flushDue() {
    if (deadlines.first() === undefined) return;
    const now = rpc("now");
    for (;;) {
      const id = deadlines.firstDue(now);
      if (id === undefined) break;
      yield* schedules.get(id)!(true);
    }
  }
  function* fire(id: number) {
    const schedule = schedules.get(id);
    if (schedule) yield* schedule();
  }
  return {timer, clear, activeTimers, fire, flushDue};
}
