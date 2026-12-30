// Spec: docs/specs/node-compat.md
// Run already-bundled tests in the current realm. No file discovery or process spawning.
import {inspect} from "node:util";
import {MockTracker,cleanupMocks,integer,invalid} from "./test-mock.ts";
import {
  assertions, contextError, createAssertions, expectation, failureFor, snapshot, validateFailure,
  type Expectation, type Failure,
} from "./test-assertions.ts";
import {abortError} from "./events.ts";
import {watchAbort} from "./event-abort-listener.ts";
import {AsyncLocalStorage, AsyncResource} from "./async-hooks.cjs";
import {tracingChannel} from "./diagnostics.ts";
import {failureText, tapEscape, tapMessage, TestOutput} from "./test-output.ts";

declare const __CAVETTO_WEB__: boolean;

// Deadlines and polling belong to the runner. Both halves must keep using
// the original timer provider even if a test installs a virtual clock.
const startDeadline = globalThis.setTimeout;
const clearDeadline = globalThis.clearTimeout;
function scheduleDeadline(callback:()=>void, ms:number) {
  if (typeof startDeadline !== "function" || typeof clearDeadline !== "function") {
    unsupported("timeouts without a timer provider");
  }
  return startDeadline(callback,ms);
}

type Options = {name?:string;fn?:Callback;tags?:readonly string[];plan?:number;only?:boolean; expectFailure?:boolean|string|object; concurrency?: number | boolean; skip?: string | boolean; todo?: string | boolean; timeout?: number; signal?: AbortSignal};
type HookOptions = Pick<Options, "signal" | "timeout">;
type Hook = {kind: HookKind; fn: Callback; options: HookOptions; running?: Promise<void>};
type Callback = (context: TestContext, done: (error?: Error) => void) => unknown;
type Input = string | Options | Callback;
type Description = {name: string; options: Options; callback: Callback | undefined};
type HookKind = "before" | "after" | "beforeEach" | "afterEach";
type Work = () => Promise<void>;

function unsupported(name: string): never {
  throw Object.assign(new Error("Unsupported test option: " + name), {code: "ENOTSUP"});
}
const noTags: readonly string[] = Object.freeze([]);
let warnedTags = false;
function testTags(tags: unknown, inherited = noTags): readonly string[] {
  if (tags === undefined) return inherited;
  if (!Array.isArray(tags)) invalid("options.tags", "an instance of Array", tags);
  if (!tags.length) return inherited;
  if (!warnedTags) {
    warnedTags = true;
    process.emitWarning("Test tags is an experimental feature and might change at any time", "ExperimentalWarning");
  }
  const values = new Set(inherited);
  for (let i = 0; i < tags.length; ++i) {
    const value = tags[i];
    const name = "options.tags[" + i + "]";
    if (typeof value !== "string") invalid(name, "of type string", value);
    const lower = value.toLowerCase();
    let reason: string | undefined;
    if (!lower) reason = "must not be empty";
    else if (/[\t-\r &|!()*]/.test(value)) {
      reason = "contains a forbidden character. Tags must not contain whitespace, " +
        "operator characters (&, |, !, (, ), *), or be the reserved words 'and', 'or', or 'not'";
    } else if (lower === "and" || lower === "or" || lower === "not") {
      reason = "must not be the reserved word 'and', 'or', or 'not'";
    }
    if (reason) {
      const rendered = inspect(value);
      const received = rendered.length > 128 ? rendered.slice(0, 128) + "..." : rendered;
      throw Object.assign(new TypeError("The property '" + name + "' " + reason + ". Received " + received),
        {code: "ERR_INVALID_ARG_VALUE"});
    }
    values.add(lower);
  }
  return Object.freeze([...values]);
}

function parse(args: Input[]): Description {
  const callback = args.find(arg => typeof arg === "function");
  const name = args.find(arg => typeof arg === "string") || callback?.name || "<anonymous>";
  const options = {...args.find(arg => typeof arg === "object")};
  for (const key of Object.keys(options)) {
    if (!["name", "fn", "tags", "plan", "skip", "todo", "only", "expectFailure", "timeout", "signal", "concurrency"].includes(key)) unsupported(key);
  }
  const limit = options.concurrency;
  if (limit != null && typeof limit !== "boolean") {
    integer(limit,"options.concurrency",1);
    if (limit>0xffffffff) range("options.concurrency");
  }
  validateLimits(options);
  if (options.fn!==undefined && typeof options.fn!=="function") invalid("options.fn","of type function",options.fn);
  if (options.plan!==undefined) planCount(options.plan, "options.plan");
  return {callback:options.fn ?? callback, name:options.name ?? name, options};
}

function range(name:string):never {
  throw Object.assign(new RangeError("The value of "+name+" is out of range"),{code:"ERR_OUT_OF_RANGE"});
}
function planCount(count: number, name: string) {
  integer(count, name, 0);
  if (count > 0xffffffff) range(name);
}
function delay(value:number,name:string) {
  if (typeof value!=="number") invalid(name,"of type number",value);
  if (!Number.isFinite(value) || value<0 || value>0x7fffffff) range(name);
}

function validateLimits({timeout, signal}: HookOptions) {
  if (timeout != null && timeout !== Infinity) delay(timeout, "options.timeout");
  if (signal !== undefined && (signal === null || typeof signal !== "object" || !("aborted" in signal))) {
    invalid("options.signal", "an instance of AbortSignal", signal);
  }
}
function createHook(kind: HookKind, fn: Callback, options: HookOptions): Hook {
  if (typeof fn !== "function") invalid("fn", "of type function", fn);
  validateLimits(options);
  return {kind, fn, options};
}

const current = new AsyncLocalStorage();
const globals: Record<HookKind, Hook[]> = {before: [], after: [], beforeEach: [], afterEach: []};
let topLevel: Promise<void> = Promise.resolve();
let pending = 0;
let onlyTopLevel = false;
let registered = false;
let failure: {name: string, error: unknown} | undefined;

function cancelledByParent() {
  return failureFor("test did not finish before its parent and was cancelled", "cancelledByParent");
}

// Suites collect declarations during their callback. A normal test must
// instead release available slots immediately so it can await its own child.
class Subtests {
  readonly limit: number;
  readonly #pending: (() => void)[] = [];
  readonly #tasks = new Set<Promise<void>>();
  #next = 0;
  #running = 0;
  #failed = 0;
  #closed = false;
  #held: boolean;
  failure: Failure | undefined;

  constructor(held: boolean, concurrency: Options["concurrency"], readonly output: TestOutput, inherited = 1) {
    this.#held = held;
    this.limit = concurrency === true ? Infinity : concurrency === false ? 1 : concurrency ?? inherited;
  }
  add(name: string, work: (output: TestOutput) => Promise<void>) {
    if (this.#closed) {
      throw failureFor("parent test has already finished", "parentAlreadyFinished");
    }
    const {output, finish} = this.output.child();
    const ready = new Promise<void>(start => this.#pending.push(start));
    const done = ready.then(() => {
      if (!this.#closed) return work(output);
      if (this.failure) {
        const error = cancelledByParent();
        output.write("FAIL " + name, failureText(error));
        throw error;
      }
    }).finally(finish);
    this.#tasks.add(done);
    const release = () => {
      this.#tasks.delete(done);
      this.#running--;
      this.#pump();
    };
    // Awaiting t.test waits for completion. A failing child still lets its
    // parent schedule and await siblings, including with concurrency one.
    const complete = done.then(release, () => {
      this.#failed++;
      release();
    });
    this.#pump();
    return this.#held ? Promise.resolve() : complete;
  }
  #pump() {
    if (this.#held) return;
    while (this.#next < this.#pending.length && (this.#closed || this.#running < this.limit)) {
      this.#running++;
      this.#pending[this.#next++]!();
    }
    if (this.#next === this.#pending.length) this.#next = this.#pending.length = 0;
  }
  get pending() { return this.#tasks.size > 0; }
  childFailure(): Failure | undefined {
    if (!this.#failed) return;
    const message = this.#failed + (this.#failed === 1 ? " subtest failed" : " subtests failed");
    return {error: failureFor(message, "subtestsFailed")};
  }
  close() {
    // Join cancelled declarations immediately, even when all slots are
    // occupied by siblings still running their teardown hooks.
    this.#closed = true;
    this.#held = false;
    this.#pump();
  }
  async drain() {
    this.#held = false;
    this.#pump();
    // Children can register further work in this parent while draining.
    while (this.#tasks.size) await Promise.allSettled(this.#tasks);
  }
}

class TestContext {
  readonly name: string;
  readonly fullName: string;
  readonly #tags: readonly string[];
  get tags() { return this.#tags; }
  readonly attempt=0;
  get workerId() { return Number(process.env.NODE_TEST_WORKER_ID) || undefined; }
  #passed = false;
  #error: Error | null = null;
  get error() { return this.#error; }
  get passed() { return this.#passed; }
  recordResult(failure: Failure | undefined, matched = false) {
    this.#passed = matched || !failure;
    this.#error = failure ? contextError(failure) : null;
  }
  waitFor<T>(condition:()=>T|Promise<T>,options:{interval?:number;timeout?:number}={}) {
    if (typeof condition!=="function") invalid("condition","of type function",condition);
    if (!options || typeof options!=="object" || Array.isArray(options)) invalid("options","of type object",options);
    const {interval=50,timeout=1000}=options;
    delay(interval,"options.interval");
    delay(timeout,"options.timeout");
    return new Promise<T>((resolve, reject) => {
      let stopped = false;
      let last: ErrorOptions | undefined;
      let retry: ReturnType<typeof setTimeout> | undefined;
      let dispose: ReturnType<typeof watch> | undefined;
      const finish = (failure?: Failure) => {
        if (stopped) return false;
        stopped = true;
        const cleanup = dispose?.();
        failure ??= cleanup;
        if (retry !== undefined) {
          try { clearDeadline(retry); }
          catch (error) { failure ??= {error}; }
        }
        if (!failure) return true;
        reject(failure.error);
        return false;
      };
      const attempt = async () => {
        retry = undefined;
        if (stopped) return;
        try {
          const result = await condition();
          if (finish()) resolve(result);
        } catch (cause) {
          if (stopped) return;
          last = {cause};
          try {
            retry = scheduleDeadline(attempt, interval);
            if (stopped) clearDeadline(retry);
          } catch (error) { finish({error}); }
        }
      };
      dispose = watch({signal: this.signal, timeout}, undefined, error => finish({error}),
        () => new Error("waitFor() timed out", last));
      // Registration itself can synchronously dispatch an abort.
      if (stopped) dispose();
      else void attempt();
    });
  }
  readonly filePath = process.argv?.[1];
  readonly mock = new MockTracker();
  #assert?: ReturnType<typeof createAssertions>;
  get assert(): ReturnType<typeof createAssertions> {
    if (this.#assert===undefined) {
      const plan=this.#plan;
      this.#assert=createAssertions(this,()=>{if (plan) this.countAssertion();});
    }
    return this.#assert;
  }
  #count=0;
  #plan?: {count:number;wait:boolean|number};
  #done:(()=>void)|undefined;
  onlyChildren=false;
  plan(count:number, options:{wait?:number|boolean}={}) {
    if (this.#plan) throw failureFor("cannot set plan more than once");
    planCount(count, "count");
    if (!options || typeof options!=="object" || Array.isArray(options)) invalid("options","of type object",options);
    const {wait=false}=options;
    if (typeof wait === "number") delay(wait, "options.wait");
    else if (typeof wait !== "boolean") invalid("options.wait","one of type boolean or number",wait);
    this.#plan={count,wait};
  }
  countAssertion() {
    if (!this.#plan) return;
    if (++this.#count>=this.#plan.count) this.#done?.();
  }
  async verifyPlan() {
    if (!this.#plan) return;
    const {count,wait}=this.#plan;
    if (this.#count < count && wait !== false) {
      let timer: ReturnType<typeof setTimeout>|undefined;
      try {
        await limited(() => new Promise<void>((resolve, reject) => {
          this.#done = resolve;
          if (typeof wait === "number") {
            timer = scheduleDeadline(() => reject(failureFor(
              `plan timed out after ${wait}ms with ${this.#count} assertions when expecting ${count}`,
              "testTimeoutFailure",
            )), wait);
          }
        }), {signal: this.signal});
      } finally {
        if (timer!==undefined) clearDeadline(timer);
        this.#done=undefined;
      }
    }
    if (this.#count !== count) throw failureFor(`plan expected ${count} assertions but received ${this.#count}`);
  }
  readonly controller = new AbortController();
  readonly signal = this.controller.signal;
  readonly hooks: Record<HookKind, Hook[]> = {before: [], after: [], beforeEach: [], afterEach: []};
  readonly children: Subtests;
  readonly suite: boolean;
  readonly ancestors: (TestContext | undefined)[];
  skipped: boolean;
  todoMode: boolean;
  #reason: string | undefined;
  constructor(name: string, suite: boolean, parent?: TestContext, options: Options = {},
              readonly expected?: Expectation, readonly output = new TestOutput()) {
    this.children = new Subtests(suite, options.concurrency, output, parent?.children.limit);
    this.ancestors = parent ? [...parent.ancestors, parent] : [undefined];
    this.name = name;
    this.#tags = options.tags ?? noTags;
    this.skipped = options.skip !== undefined && options.skip !== false;
    this.todoMode = options.todo !== undefined && options.todo !== false;
    this.#reason = typeof options.skip === "string" ? options.skip :
      typeof options.todo === "string" ? options.todo : undefined;
    this.suite = suite;
    this.fullName = parent ? parent.fullName + " > " + name : name;
  }
  test = (...args: Input[]) => schedule(parse(args), false, this);
  before = register("before", this);
  after = register("after", this);
  beforeEach = register("beforeEach", this);
  afterEach = register("afterEach", this);
  runOnly(enabled: boolean) { this.onlyChildren = !!enabled; }
  skip(message?: string) { this.skipped = true; this.#reason = message; }
  todo(message?: string) { this.todoMode = true; this.#reason = message; }
  reportDirective(status: "SKIP" | "TODO") {
    const detail = typeof this.#reason === "string" && this.#reason ? " # " + tapEscape(this.#reason) : "";
    this.output.write(status + " " + this.fullName + detail);
  }
  diagnostic(message: unknown) {
    this.output.write(tapMessage({nesting: this.ancestors.length - 1, message}));
  }
  log(message: string, data?: unknown) {
    if (typeof message !== "string") invalid("message", "of type string", message);
    this.output.write(tapMessage({nesting: this.ancestors.length - 1, message, data}));
  }
}

function invoke(body: Callback, context: TestContext): Promise<void> {
  return new Promise((resolve, reject) => {
    if (body.length !== 2) {
      const result = Reflect.apply(body, context, [context]);
      void Promise.resolve(result).then(() => resolve(), reject);
      return;
    }
    let calls = 0;
    let returned = false;
    let early: Error | undefined;
    const finish = (error?: Error) => error ? reject(error) : resolve();
    const result = body.call(context, context, error => {
      if (++calls === 2) {
        throw Object.assign(new Error("callback invoked multiple times"), {code: "ERR_TEST_FAILURE"});
      }
      if (calls > 1) return;
      if (returned) finish(error);
      else early = error;
    });
    returned = true;
    // A synchronous done() cannot hide a conflicting returned Promise.
    if (result instanceof Promise) {
      void result.catch(reject);
      reject(failureFor("passed a callback but also returned a Promise", "callbackAndPromisePresent"));
    } else if (calls) finish(early);
  });
}

// A test owns one deadline across its body, descendants and assertion plan.
// Hooks have their own deadlines. Teardown can still run after cancellation.
function watch(
  {timeout, signal}: HookOptions, parent: AbortSignal | undefined,
  stop: (error: unknown) => void, timeoutError?: () => Error, parentError?: () => Error,
) {
  const listeners: ReturnType<typeof watchAbort>[] = [];
  let timer: ReturnType<typeof setTimeout> | undefined;
  let notify: typeof stop | undefined = stop;
  const cancel = (reason: () => unknown) => {
    const callback = notify;
    if (!callback) return;
    // Retire the listener before reading a foreign signal's reason. Its
    // getter can dispatch another abort or throw while a test is waiting.
    notify = undefined;
    let error: unknown;
    try { error = reason(); }
    catch (cause) { error = cause; }
    callback(error);
  };
  const dispose = (): Failure | undefined => {
    // A user-supplied remover can throw or dispatch another abort. Retire
    // delivery first, then attempt every release and retain the first error.
    notify = undefined;
    let failure: Failure | undefined;
    if (timer !== undefined) {
      const handle = timer;
      timer = undefined;
      try { clearDeadline(handle); }
      catch (error) { failure = {error}; }
    }
    for (const listener of listeners.splice(0)) {
      try { listener(); }
      catch (error) { failure ??= {error}; }
    }
    return failure;
  };
  try {
    for (const source of new Set([signal, parent])) {
      if (!source) continue;
      const onAbort = () => cancel(source === parent && parentError ? parentError : () => abortError(source));
      const aborted = source.aborted;
      if (!aborted) listeners.push(watchAbort(source, onAbort));
      if (aborted || !notify || source.aborted) {
        onAbort();
        return dispose;
      }
    }
    if (timeout != null && timeout !== Infinity) {
      timer = scheduleDeadline(() => cancel(() => timeoutError?.() ?? failureFor(
        "test timed out after " + timeout + "ms", "testTimeoutFailure"
      )), timeout);
    }
    return dispose;
  } catch (error) {
    dispose();
    throw error;
  }
}

async function limited(work: Work, options: HookOptions, parent?: AbortSignal) {
  let dispose: ReturnType<typeof watch> | undefined;
  try {
    await new Promise<void>((resolve, reject) => {
      let stopped = false;
      dispose = watch(options, parent, error => { stopped = true; reject(error); });
      if (!stopped) void work().then(resolve, reject);
    });
  } catch (error) {
    dispose?.();
    throw error;
  }
  const failure = dispose?.();
  if (failure) throw failure.error;
}

async function runHooks(hooks: Hook[], context: TestContext, teardown = false) {
  // A test's own cancellation still permits teardown. Its parent's deadline
  // also bounds the wait for descendants, including an already running hook.
  const signal = teardown ? context.ancestors.at(-1)?.signal : context.signal;
  for (const {kind, fn, options, running} of hooks) {
    if (running) {
      await running;
      continue;
    }
    try {
      if (teardown && signal?.aborted) {
        // Give cleanup its normal invocation, but an unresolved return value
        // cannot hold the cancelled parent's queue or produce a late rejection.
        if (!options.signal?.aborted) void invoke(fn, context).catch(() => {});
        continue;
      }
      await limited(() => invoke(fn, context), options, signal);
    } catch (cause) {
      if (teardown && signal?.aborted) throw cancelledByParent();
      throw failureFor("failed running " + kind + " hook", "hookFailed", {cause});
    }
  }
}

async function runEach(context: TestContext, kind: "beforeEach" | "afterEach") {
  const teardown = kind === "afterEach";
  const order = teardown ? context.ancestors.slice().reverse() : context.ancestors;
  for (const owner of order) {
    const hooks = (owner?.hooks ?? globals)[kind];
    if (hooks.length) await current.run(owner, () => runHooks(hooks, context, teardown));
  }
}

const testChannel = tracingChannel("node.test");
function testTrace(context: TestContext) {
  const event = {
    __proto__: null, name: context.name, file: context.filePath,
    nesting: context.ancestors.length - 1, type: context.suite ? "suite" : "test",
  };
  let end = () => testChannel.end.publish(event);
  let fail = (error: unknown) => testChannel.error.publish(Object.setPrototypeOf({...event, error}, null));
  return {
    run(callback: Callback | undefined) {
      const body = () => callback ? invoke(callback, context) : Promise.resolve();
      if (!testChannel.start.hasSubscribers) return body();
      return testChannel.start.runStores(event, () => {
        // End and error can run long after the subscriber's store scope unwinds.
        end = AsyncResource.bind(end);
        fail = AsyncResource.bind(fail);
        return body();
      });
    },
    error(error: unknown) { if (testChannel.error.hasSubscribers) fail(error); },
    end() { if (testChannel.end.hasSubscribers) end(); },
  };
}

async function execute(description: Description, suite: boolean, parent?: TestContext, expected?: Expectation, output?: TestOutput) {
  const {callback, name, options} = description;
  const context = new TestContext(name, suite, parent, options, expected, output);
  if (options.skip || ((parent?.onlyChildren ?? onlyTopLevel) && !options.only)) {
    context.reportDirective("SKIP");
    return;
  }
  if (options.plan!==undefined) context.plan(options.plan);
  const mocks = context.mock;
  let failure: Failure | undefined;
  let cleanupFailure: Failure | undefined;
  let matched=false;
  try {
    await current.run(context, async () => {
      const {children} = context;
      const trace = testTrace(context);
      const cancel = (error: unknown) => {
        children.failure ??= {error};
        children.close();
        context.controller.abort(error);
      };
      let dispose: ReturnType<typeof watch> | undefined;
      let started = false;
      let each = false;
      try {
        dispose = watch(options, parent?.signal, cancel, undefined, cancelledByParent);
        started = !context.signal.aborted;
        each = started && !suite && !context.skipped;
        if (each) await runEach(context, "beforeEach");
        if (callback || testChannel.start.hasSubscribers) {
          await limited(() => trace.run(callback), {signal: context.signal});
        }
        await runHooks(context.hooks.before, context);
        if (suite && context.skipped) children.close();
        await children.drain();
        if (!children.failure) {
          await context.verifyPlan();
          if (children.pending) await children.drain();
        }
      } catch (error) {
        if (started) trace.error(context.signal.aborted && children.failure ? children.failure.error : error);
        children.failure ??= {error};
        if (children.pending) {
          cancel(error);
          await children.drain();
        }
      } finally {
        const cleanup = dispose?.();
        children.close();
        const original = children.failure;
        if (expected && !context.skipped) {
          children.failure = validateFailure(expected,children.failure);
          matched = !children.failure;
        }
        context.recordResult(children.failure ?? original, matched);
        const hookFailed = (error: unknown) => {
          if (children.failure || matched) return;
          trace.error(error);
          children.failure = {error};
          context.recordResult(children.failure);
        };
        if (cleanup) hookFailed(cleanup.error);
        if (each) {
          try {
            await runEach(context, "afterEach");
          } catch (error) {
            hookFailed(error);
          }
        }
        try {
          await runHooks(context.hooks.after, context, true);
        } catch (error) {
          hookFailed(error);
        }
        // As in Node's postRun, a parent's own failure takes precedence.
        // Each direct child is counted once, independently of its descendants.
        if (!children.failure) {
          children.failure = children.childFailure();
          if (children.failure) context.recordResult(children.failure);
        }
        try { context.controller.abort(); }
        finally { if (started) trace.end(); }
      }
      if (children.failure) throw children.failure.error;
    });
  } catch (error) {
    failure = {error};
  } finally {
    try { cleanupMocks(mocks); }
    catch (error) { cleanupFailure = {error}; }
  }
  try {
    // TODO permits a test failure, but a failed restore can affect later tests.
    if (cleanupFailure && (!failure || context.todoMode)) throw cleanupFailure.error;
    if (failure) throw failure.error;
    if (context.skipped) return context.reportDirective("SKIP");
    if (context.todoMode) return context.reportDirective("TODO");
    if (matched) {
      const label = typeof expected?.label === "string" && expected.label ? " " + tapEscape(expected.label) : "";
      context.output.write("PASS " + context.fullName + " # EXPECTED FAILURE" + label);
      return;
    }
    context.output.write("PASS " + context.fullName);
  } catch (error) {
    if (context.passed || !context.error || (context.todoMode && cleanupFailure)) context.recordResult({error});
    if (context.todoMode && !cleanupFailure) return context.reportDirective("TODO");
    context.output.write("FAIL " + context.fullName, failureText(error));
    throw error;
  }
}

let rootContext:TestContext|undefined;
function schedule(description: Description, suite: boolean, parent?: TestContext): Promise<void> {
  // Snapshot declarations before a queued test can observe later mutations.
  description.options.tags = testTags(description.options.tags, parent?.tags);
  if (parent?.todoMode && (description.options.todo === undefined || description.options.todo === false)) {
    description.options.todo = true;
  }
  if (description.options.only) {
    if (parent) parent.onlyChildren=true;
    else onlyTopLevel=true;
  }
  const expected = expectation(description.options.expectFailure) ?? parent?.expected;
  parent?.countAssertion();
  const work = (output?: TestOutput) => execute(description, suite, parent, expected, output);
  if (parent) {
    const name = parent.fullName + " > " + description.name;
    if (parent.suite || !parent.hooks.before.length) return parent.children.add(name, work);
    const before = parent.hooks.before.slice();
    return parent.children.add(name, async output => {
      try { await runHooks(before, parent); }
      catch (error) {
        output.write("FAIL " + name, failureText(error));
        throw error;
      }
      await work(output);
    });
  }
  if (!__CAVETTO_WEB__ && !registered) {
    registered = true;
    process.on("exit", () => {
      if (failure) throw new Error(failure.name + ": " + failureText(failure.error));
      if (pending) throw new Error("Unfinished top-level tests: " + pending);
    });
  }
  pending++;
  const done = topLevel.then(async () => {
    const root=rootContext ??= new TestContext("<root>",true);
    let failed = false;
    try {
      // A root before hook runs once. Every top-level child must observe
      // that same outcome, including a rejection from an earlier child.
      for (const hook of globals.before) {
        hook.running ??= runHooks([hook], root);
        await hook.running;
      }
      await work();
    } catch (error) {
      failed = true;
      throw error;
    } finally {
      if (pending===1) {
        try {
          await runHooks(globals.after.splice(0),root,true);
        } catch (error) {
          if (!failed) throw error;
        }
      }
    }
  });
  topLevel = done.then(
    () => { pending--; },
    error => {
      pending--;
      failure ??= {name: description.name, error};
      process.exitCode = 1;
    },
  );
  // The runner reports failure through its diagnostics and exit status.
  // Awaiting a top-level declaration, like awaiting t.test(), is a join.
  return topLevel;
}

function define(suite: boolean) {
  const start = (...args: Input[]) => schedule(parse(args), suite, getTestContext());
  return Object.assign(start, {
    skip: (...args: Input[]) => startWith("skip", args),
    todo: (...args: Input[]) => startWith("todo", args),
    only: (...args: Input[]) => startWith("only", args),
    expectFailure: (...args: Input[]) => startWith("expectFailure", args),
  });
  function startWith(key: "skip" | "todo" | "only" | "expectFailure", args: Input[]) {
    const item = parse(args);
    item.options = {...item.options, [key]: true};
    return schedule(item, suite, getTestContext());
  }
}

function getTestContext(): TestContext | undefined { return current.getStore(); }
function register(kind: HookKind, owner?: TestContext) {
  return (fn: Callback, options?: HookOptions) => {
    const parent = owner ?? getTestContext();
    const hook = createHook(kind, fn, {...options});
    // An ordinary test is already running. Begin its before hook now and
    // let every subsequent child await the same execution exactly once.
    if (kind === "before" && parent && !parent.suite) {
      hook.running = runHooks([hook], parent);
      void hook.running.catch(error => { parent.children.failure ??= {error}; });
    }
    (parent?.hooks ?? globals)[kind].push(hook);
  };
}
const test = define(false);
const suite = define(true);
export const runner = Object.assign(test, {
  test, it: test, suite, describe: suite, getTestContext,
  mock: new MockTracker(), assert: assertions, snapshot,
  before: register("before"), beforeEach: register("beforeEach"),
  after: register("after"), afterEach: register("afterEach"),
  run: () => unsupported("file discovery"),
});
