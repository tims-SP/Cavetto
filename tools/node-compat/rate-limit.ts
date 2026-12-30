// Spec: docs/specs/node-compat.md
import {resistAbort} from "./abort.ts";

type Work = (...args: unknown[]) => unknown;
type Options = {signal?: AbortSignal};
type Job = {args: unknown[]; promise: Promise<unknown>; resolve: (result: unknown) => void; reject: (error: unknown) => void};
function job(args: unknown[]): Job {
  let resolve!: Job["resolve"], reject!: Job["reject"];
  const promise = new Promise<unknown>((ok, fail) => {resolve = ok; reject = fail;});
  return {args, promise, resolve, reject};
}
function invalid(): never {
  throw Object.assign(new TypeError("Invalid argument type"), {code:"ERR_INVALID_ARG_TYPE"});
}
function range(value: number, min: number, max = Number.MAX_SAFE_INTEGER) {
  if (typeof value !== "number") invalid();
  if (!Number.isInteger(value) || value < min || value > max)
    throw Object.assign(new RangeError("Number out of range"), {code:"ERR_OUT_OF_RANGE"});
}
function cancelled(cause: unknown) {
  return Object.assign(new Error("The operation was aborted", {cause}), {name:"AbortError",code:"ABORT_ERR"});
}
function validate(fn: Work, delay: number, options: Options, flags: unknown[]) {
  if (typeof fn !== "function" || !options || typeof options !== "object" || Array.isArray(options)) invalid();
  range(delay,0,0x7fffffff);
  for (const flag of flags) if (flag !== undefined && typeof flag !== "boolean") invalid();
  const {signal} = options;
  if (signal !== undefined && !(signal instanceof AbortSignal)) invalid();
  if (signal?.aborted) throw cancelled(signal.reason);
  return signal;
}

class Queue {
  jobs: Job[] = [];
  timer: NodeJS.Timeout | undefined;
  referenced = true;
  #abortError: Error | undefined;
  readonly #signal: AbortSignal | undefined;
  readonly #reset: (() => void) | undefined;
  constructor(signal: AbortSignal | undefined, reset?: () => void) {
    this.#signal = signal;
    this.#reset = reset;
  }
  listen() {
    if (this.#signal && !this.abortError) resistAbort(this.#signal, () => this.#abort());
  }
  #abort() {
    if (this.#abortError) return;
    this.#abortError = cancelled(this.#signal?.reason);
    this.#cancel(this.#abortError);
  }
  get abortError() {
    // A preceding abort listener may re-enter this wrapper before ours runs.
    if (this.#signal?.aborted) this.#abort();
    return this.#abortError;
  }
  schedule(fn: () => void, delay: number) {
    try {
      this.timer = setTimeout(() => {this.timer = undefined; fn();}, delay);
      if (this.abortError) this.clear();
      else if (!this.referenced) this.timer.unref();
    } catch (error) {
      // No timer can drain this batch. Reject it without refunding capacity
      // already consumed by throttle calls that started successfully.
      this.clear();
      this.#rejectPending(error);
      return {error};
    }
    return undefined;
  }
  clear() {
    clearTimeout(this.timer);
    this.timer = undefined;
  }
  #cancel(error: Error) {
    this.clear();
    this.#reset?.();
    this.#rejectPending(error);
  }
  #rejectPending(error: unknown) {
    for (const entry of this.jobs.splice(0)) entry.reject(error);
  }
  attach(fn: Work, wrapper: Work) {
    const cancel = (reason?: unknown) => this.#cancel(cancelled(reason));
    Object.defineProperties(wrapper, {
      name:{value:fn.name}, length:{value:fn.length},
      pending:{get:() => this.jobs.at(-1)?.promise ?? null},
      pendingCount:{get:() => this.jobs.length},
    });
    return Object.assign(wrapper, {cancel,
      ref: () => {this.referenced = true; this.timer?.ref(); return wrapper;},
      unref: () => {this.referenced = false; this.timer?.unref(); return wrapper;},
    });
  }
}

export function debounce(fn: Work, delay: number, options: Options & {leading?: boolean; rejectOnCancel?: boolean} = {}) {
  const signal = validate(fn, delay, options, [options?.leading,options?.rejectOnCancel]);
  const {leading,rejectOnCancel} = options;
  const queue = new Queue(signal);
  let deadline = 0;
  function run(batch: Job[]) {
    try {
      const value = Promise.resolve(fn.apply(wrapper, batch[batch.length - 1]!.args));
      for (const item of batch) item.resolve(value);
    } catch (error) {
      for (const item of batch) item.reject(error);
    }
  }
  function flush() {
    if (!queue.jobs.length) return;
    if (queue.abortError) return;
    queue.clear();
    run(queue.jobs.splice(0));
  }
  function expire() {
    const remaining = deadline-performance.now();
    if (remaining > 0) queue.schedule(expire,Math.ceil(remaining));
    else flush();
  }
  function wrapper(...args: unknown[]) {
    if (queue.abortError) return Promise.reject(queue.abortError);
    const first = !queue.timer;
    deadline = performance.now()+delay;
    if (first) {
      const failure = queue.schedule(expire,delay);
      if (failure) return Promise.reject(failure.error);
    }
    if (queue.abortError) return Promise.reject(queue.abortError);
    const item = job(args);
    if (queue.abortError) item.reject(queue.abortError);
    else if (leading && first) run([item]);
    else {
      const previous = queue.jobs.at(-1);
      if (previous && rejectOnCancel) queue.jobs.pop();
      queue.jobs.push(item);
      if (previous) {
        if (rejectOnCancel) previous.reject(cancelled(undefined));
        // Only the latest promise in a batch owns an unhandled rejection.
        try {void previous.promise.catch(() => undefined);}
        catch { /* A custom Promise species cannot unschedule the new call. */ }
      }
    }
    return item.promise;
  }
  const debounced = Object.assign(queue.attach(fn,wrapper),{flush});
  queue.listen();
  return debounced;
}

type Limit = Options & {strict?: boolean; maxPending?: number; overflow?: "drop"|"queue"; concurrency?: number};
export function throttle(fn: Work, limit: number, interval: number, options: Limit = {}) {
  const signal = validate(fn,interval,options,[options?.strict]);
  range(limit,1);
  const {strict,concurrency=Infinity,maxPending=Infinity,overflow="queue"} = options;
  if (overflow !== "drop" && overflow !== "queue")
    throw Object.assign(new TypeError("Invalid overflow"), {code:"ERR_INVALID_ARG_VALUE"});
  if (concurrency !== Infinity) range(concurrency,1);
  if (maxPending !== Infinity) range(maxPending,0);
  let active = 0, used = 0, until = 0;
  const starts: number[] = [];
  const queue = new Queue(signal, () => { starts.length = used = until = 0; });
  function wait(now: number) {
    if (strict) {
      while (starts.length && starts[0]! + interval <= now) starts.shift();
      return starts.length >= limit ? starts[0]! + interval - now : 0;
    }
    if (now >= until) used = 0;
    return used >= limit ? until - now : 0;
  }
  function hasImmediateCapacity() {
    return !queue.abortError && !queue.jobs.length && active < concurrency && !wait(performance.now());
  }
  async function start(item: Job) {
    active++;
    try {item.resolve(await fn.apply(wrapper,item.args));}
    catch (error) {item.reject(error);}
    finally {active--; drain();}
  }
  let draining = false;
  function drain() {
    if (draining) return;
    draining = true;
    try {
      while (queue.jobs.length && active < concurrency && !queue.abortError) {
        const now = performance.now();
        const remaining = wait(now);
        if (remaining > 0) {
          if (!queue.timer) queue.schedule(drain,Math.ceil(remaining));
          return;
        }
        if (strict) starts.push(now);
        else if (used++ === 0) until = now + interval;
        void start(queue.jobs.shift()!);
      }
    } finally {draining = false;}
  }
  function wrapper(...args: unknown[]) {
    if (queue.abortError) return Promise.reject(queue.abortError);
    const item = job(args);
    if (queue.abortError) item.reject(queue.abortError);
    else if (!hasImmediateCapacity() && (overflow === "drop" || queue.jobs.length >= maxPending)) {
      item.reject(Object.assign(new Error("The call was dropped by the throttled function"), {code:"ERR_THROTTLED"}));
      try {void item.promise.catch(() => undefined);}
      catch {
        // Preserve the original ERR_THROTTLED rejection.
      }
    } else {
      queue.jobs.push(item);
      drain();
    }
    return item.promise;
  }
  Object.defineProperty(wrapper,"activeCount",{get:()=>active});
  const throttled = Object.assign(queue.attach(fn,wrapper),{hasImmediateCapacity});
  queue.listen();
  return throttled;
}
