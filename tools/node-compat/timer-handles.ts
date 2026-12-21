import {AsyncResource} from "./async-hooks.cjs";

type Operation = "timer" | "immediate" | "clear" | "timer_ref";
type Control = (op: Operation, ...args: (number | boolean)[]) => boolean;
type Callback = (...args: unknown[]) => void;

export function createTimers(rpc: Control, allocate: () => number) {
  // Keep the user-visible numeric id stable on refresh. A stale event already
  // copied out of the native queue must never fire a replacement schedule.
  const handles = new Map<number, Handle>();
  const schedules = new Map<number, (early?: boolean) => void>();
  // Native sleeps run independently. Equal-delay timers have ordered first
  // deadlines, including intervals and timers reinserted by refresh().
  const firstByDelay = new Map<number, Set<number>>();
  function forgetFirst(delay: number, id: number) {
    const pending = firstByDelay.get(delay);
    if (pending?.delete(id) && !pending.size) firstByDelay.delete(delay);
  }

  const firing = new Set<Handle>();
  class Handle {
    readonly #id = allocate();
    #schedule = this.#id;
    #referenced = true;
    #closed = false;
    #resource: InstanceType<typeof AsyncResource> | undefined;
    readonly #callback: Callback;
    readonly #args: unknown[];
    readonly #delay: number;
    readonly #repeat: boolean;
    readonly #immediate: boolean;

    constructor(fn: Callback, delay: number, repeat: boolean, args: unknown[], immediate: boolean) {
      this.#callback = fn;
      this.#delay = delay;
      this.#repeat = repeat;
      this.#args = args;
      this.#immediate = immediate;
      this.#start();
    }

    #start() {
      const admitted = this.#immediate
        ? rpc("immediate", this.#schedule)
        : rpc("timer", this.#schedule, this.#delay, this.#repeat);
      if (!admitted) throw Object.assign(new Error("timer budget exceeded"), {code: "ENOBUFS"});
      try {
        this.#resource = new AsyncResource(this.#immediate ? "Immediate" : "Timeout");
      } catch (error) {
        rpc("clear", this.#schedule);
        throw error;
      }
      if (!this.#referenced) rpc("timer_ref", this.#schedule, false);
      handles.set(this.#id, this);
      const id = this.#schedule;
      if (this.#immediate) {
        schedules.set(id, () => this.#fire());
        return;
      }
      let group = firstByDelay.get(this.#delay);
      if (!group) firstByDelay.set(this.#delay, group = new Set());
      group.add(id);
      let skipNext = false;
      schedules.set(id, (early = false) => {
        if (skipNext) { skipNext = false; return; }
        if (!early) {
          const pending = firstByDelay.get(this.#delay);
          if (pending && pending.has(id)) {
            for (const prior of pending) {
              if (prior === id) break;
              if (!pending.has(id)) return;
              schedules.get(prior)?.(true);
            }
          }
        }
        if (!schedules.has(id)) return;
        forgetFirst(this.#delay, id);
        if (early) {
          // The next native interval notification belongs to this first tick.
          if (this.#repeat) skipNext = true;
          else rpc("clear", id);
        }
        this.#fire();
      });
    }

    #remove() {
      handles.delete(this.#id);
      schedules.delete(this.#schedule);
      forgetFirst(this.#delay, this.#schedule);
      this.#resource = undefined;
    }

    #fire() {
      const resource = this.#resource;
      if (!resource) return;
      if (!this.#repeat) {
        this.#remove();
        if (!this.#immediate) firing.add(this);
      }
      try {
        resource.runInAsyncScope(this.#callback, this, ...this.#args);
      } finally {
        firing.delete(this);
        if (!this.#repeat) resource.emitDestroy();
      }
    }

    #reference(value: boolean) {
      if (this.#resource && this.#referenced !== value) rpc("timer_ref", this.#schedule, value);
      this.#referenced = value;
      return this;
    }
    ref() { return this.#reference(true); }
    unref() { return this.#reference(false); }
    get _idleTimeout() { return this.#delay; }
    get _destroyed() { return !this.#resource; }
    hasRef() { return this.#referenced; }
    activeName() {
      if (!this.#referenced || this.#closed) return undefined;
      return this.#immediate ? "Immediate" : "Timeout";
    }
    refresh() {
      if (this.#closed || this.#immediate) return this;
      this.#cancel();
      this.#schedule = allocate();
      this.#start();
      return this;
    }

    #cancel() {
      const resource = this.#resource;
      if (resource) {
        this.#remove();
        rpc("clear", this.#schedule);
        resource.emitDestroy();
      }
    }

    close() {
      this.#closed = true;
      this.#cancel();
      return this;
    }

    [Symbol.toPrimitive]() { return this.#id; }
    [Symbol.dispose]() { this.close(); }
  }

  function timer(fn: Callback, ms = 1, repeat = false, args: unknown[] = [], immediate = false) {
    if (typeof fn !== "function") {
      throw Object.assign(new TypeError("callback must be a function"), {code: "ERR_INVALID_ARG_TYPE"});
    }
    const delay = Math.trunc(+ms);
    return new Handle(fn, delay > 0 && delay <= 2147483647 ? delay : 1, repeat, args, immediate);
  }

  function clear(value: unknown) {
    if (value instanceof Handle) value.close();
    else if (typeof value === "number" || typeof value === "string") handles.get(+value)?.close();
  }

  function activeTimers() {
    const active = [];
    for (const handle of new Set([...handles.values(), ...firing])) {
      const name = handle.activeName();
      if (name) active.push(name);
    }
    return active;
  }
  return {timer, clear, activeTimers, fire: (id: number) => schedules.get(id)?.()};
}
