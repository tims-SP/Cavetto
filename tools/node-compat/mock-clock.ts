// Spec: docs/specs/node-compat.md
import {TimerDeadlines} from "./timer-deadlines.ts";
import {received} from "./argument-errors.ts";

// Match NodeIo::timer's per-realm admission limit. Re-entrant tick calls
// share one callback budget so an interval cannot monopolize the host.
const limit = 16_384;
const toNumber = Number;
const {isFinite: finite, MAX_SAFE_INTEGER: maxId} = Number;
type Callback = (...args:unknown[]) => unknown;

function exhausted(): never {
  throw Object.assign(new Error("Mock timer budget exceeded"), {code:"ENOBUFS"});
}

export function invalidState(message:string): never {
  throw Object.assign(new Error("Invalid state: " + message), {code:"ERR_INVALID_STATE"});
}

export function checkTime(value:number, name = "time"): void {
  if (typeof value !== "number") {
    throw Object.assign(new TypeError('The "' + name + '" argument must be of type number. Received ' + received(value)),
      {code:"ERR_INVALID_ARG_TYPE"});
  }
  if (!finite(value) || value < 0) {
    throw Object.assign(new TypeError("Invalid time value " + value), {code:"ERR_INVALID_ARG_VALUE"});
  }
}

class Timeout {
  constructor(readonly id:number, readonly callback:Callback, public runAt:number,
    public interval:number|undefined, readonly args:unknown[], clear:()=>void) {
    this.#clear = clear;
  }
  readonly #clear:()=>void;
  hasRef() { return true; }
  ref() { return this; }
  unref() { return this; }
  refresh() { return this; }
  close() { this.#clear(); return this; }
  [Symbol.dispose]() { this.#clear(); }
}

// One instance per enable(). Old closures and handles can never resolve a
// reused numeric id in a later generation.
export class MockClock {
  readonly #queue = new TimerDeadlines();
  readonly #timers = new Map<number, Timeout>();
  #now:number;
  #serial = 0;
  #active = true;
  #depth = 0;
  #remaining = 0;

  constructor(now:number) { this.#now = now; }
  now = () => this.#now;

  setTime(time:number): void {
    checkTime(time);
    this.#now = time;
  }

  #schedule(callback:Callback, ms:number, repeat:boolean, args:unknown[]) {
    if (!this.#active) invalidState("MockTimers is disabled");
    if (typeof callback !== "function") {
      throw Object.assign(new TypeError('The "callback" argument must be of type function. Received ' + received(callback)),
        {code:"ERR_INVALID_ARG_TYPE"});
    }
    if (this.#timers.size >= limit || this.#serial >= maxId) exhausted();
    // Coercion can call application code which resets this generation or
    // consumes the last slot. Only admit a timer after it has returned.
    const delay = toNumber(ms);
    const duration = finite(delay) && delay <= 0x7fffffff ? delay : 1;
    if (!this.#active) invalidState("MockTimers is disabled");
    if (this.#timers.size >= limit || this.#serial >= maxId) exhausted();
    const id = ++this.#serial;
    const timer:Timeout = new Timeout(id,callback,this.#now + duration,repeat ? duration : undefined,args,
      () => this.clear(timer));
    this.#timers.set(id, timer);
    this.#queue.add(id, timer.runAt);
    return timer;
  }

  setTimeout = (callback:Callback, delay = 1, ...args:unknown[]) => this.#schedule(callback,delay,false,args);
  setInterval = (callback:Callback, delay = 1, ...args:unknown[]) => this.#schedule(callback,delay,true,args);
  setImmediate = (callback:Callback, ...args:unknown[]) => this.#schedule(callback,-1,false,args);

  clear = (handle:unknown) => {
    if (!(handle instanceof Timeout) || this.#timers.get(handle.id) !== handle) return;
    this.#timers.delete(handle.id);
    this.#queue.remove(handle.id);
    handle.interval = undefined;
  };

  tick(time = 1): void {
    checkTime(time);
    const target = this.#now + time;
    if (!finite(target)) exhausted();
    this.#now = target;
    if (this.#depth++ === 0) this.#remaining = limit;
    try {
      while (this.#active) {
        const id = this.#queue.firstDue(this.#now);
        if (id === undefined) return;
        if (this.#remaining-- <= 0) exhausted();
        const timer = this.#timers.get(id)!;
        const due = timer.runAt;
        // The callback may cancel its own handle, advance the clock or
        // throw. Only an invocation that returns normally consumes a turn.
        Reflect.apply(timer.callback, undefined, timer.args);
        if (this.#timers.get(id) !== timer || timer.runAt !== due) continue;
        if (timer.interval === undefined) this.clear(timer);
        else {
          timer.runAt += timer.interval;
          this.#queue.add(id, timer.runAt);
        }
      }
    } finally {
      this.#depth--;
    }
  }

  runAll(): void {
    if (!this.#timers.size) return;
    // A repeating timer or a newly scheduled timeout beyond this horizon
    // belongs to the next advance.
    let until = this.#now;
    for (const timer of this.#timers.values()) until = Math.max(until, timer.runAt);
    this.tick(until - this.#now);
  }

  reset(): void {
    this.#active = false;
    this.#now = 0;
    // Reset does not depend on the application retaining writable handles.
    for (const id of this.#timers.keys()) this.#queue.remove(id);
    this.#timers.clear();
  }
}
