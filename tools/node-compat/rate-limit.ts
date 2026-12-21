// Spec: docs/specs/node-compat.md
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
  if (options.signal !== undefined && !(options.signal instanceof AbortSignal)) invalid();
  if (options.signal?.aborted) throw cancelled(options.signal.reason);
}

class Queue {
  jobs: Job[] = [];
  timer: NodeJS.Timeout | undefined;
  referenced = true;
  schedule(fn: () => void, delay: number) {
    this.timer = setTimeout(() => {this.timer = undefined; fn();}, delay);
    if (!this.referenced) this.timer.unref();
  }
  clear() {
    clearTimeout(this.timer);
    this.timer = undefined;
  }
  cancel(reason: unknown) {
    this.clear();
    const error = cancelled(reason);
    for (const entry of this.jobs.splice(0)) entry.reject(error);
  }
  attach(fn: Work, wrapper: Work, signal: AbortSignal | undefined, cancel: (cause?: unknown) => void) {
    signal?.addEventListener("abort", () => cancel(signal.reason), {once:true});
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
  validate(fn, delay, options, [options?.leading,options?.rejectOnCancel]);
  const {signal,leading,rejectOnCancel} = options;
  const queue = new Queue();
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
    if (signal?.aborted) return queue.cancel(signal.reason);
    queue.clear();
    run(queue.jobs.splice(0));
  }
  function expire() {
    const remaining = deadline-performance.now();
    if (remaining > 0) queue.schedule(expire,Math.ceil(remaining));
    else flush();
  }
  function wrapper(...args: unknown[]) {
    if (signal?.aborted) return Promise.reject(cancelled(signal.reason));
    const first = !queue.timer;
    deadline = performance.now()+delay;
    if (first) queue.schedule(expire,delay);
    const item = job(args);
    if (leading && first) run([item]);
    else {
      const previous = queue.jobs.at(-1);
      if (previous) {
        // Only the latest promise in a batch owns an unhandled rejection.
        void previous.promise.catch(() => undefined);
        if (rejectOnCancel) queue.jobs.pop()!.reject(cancelled(undefined));
      }
      queue.jobs.push(item);
    }
    return item.promise;
  }
  return Object.assign(queue.attach(fn,wrapper,signal,reason=>queue.cancel(reason)),{flush});
}

type Limit = Options & {strict?: boolean; maxPending?: number; overflow?: "drop"|"queue"; concurrency?: number};
export function throttle(fn: Work, limit: number, interval: number, options: Limit = {}) {
  validate(fn,interval,options,[options?.strict]);
  range(limit,1);
  const {signal,strict,concurrency=Infinity,maxPending=Infinity,overflow="queue"} = options;
  if (overflow !== "drop" && overflow !== "queue")
    throw Object.assign(new TypeError("Invalid overflow"), {code:"ERR_INVALID_ARG_VALUE"});
  if (concurrency !== Infinity) range(concurrency,1);
  if (maxPending !== Infinity) range(maxPending,0);
  const queue = new Queue();
  let active = 0, used = 0, until = 0;
  const starts: number[] = [];
  function wait(now: number) {
    if (strict) {
      while (starts.length && starts[0]! + interval <= now) starts.shift();
      return starts.length >= limit ? starts[0]! + interval - now : 0;
    }
    if (now >= until) used = 0;
    return used >= limit ? until - now : 0;
  }
  function hasImmediateCapacity() {
    return !signal?.aborted && !queue.jobs.length && active < concurrency && !wait(performance.now());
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
      while (queue.jobs.length && active < concurrency && !signal?.aborted) {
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
  function cancel(reason?: unknown) {
    starts.length = used = until = 0;
    queue.cancel(reason);
  }
  function wrapper(...args: unknown[]) {
    if (signal?.aborted) return Promise.reject(cancelled(signal.reason));
    const item = job(args);
    if (!hasImmediateCapacity() && (overflow === "drop" || queue.jobs.length >= maxPending)) {
      item.reject(Object.assign(new Error("The call was dropped by the throttled function"), {code:"ERR_THROTTLED"}));
      void item.promise.catch(() => undefined);
    } else {
      queue.jobs.push(item);
      drain();
    }
    return item.promise;
  }
  Object.defineProperty(wrapper,"activeCount",{get:()=>active});
  return Object.assign(queue.attach(fn,wrapper,signal,cancel),{hasImmediateCapacity});
}
