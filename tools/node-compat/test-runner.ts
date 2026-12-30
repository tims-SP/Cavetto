// Spec: docs/specs/node-compat.md
// Run already-bundled tests in the current realm. No file discovery or process spawning.
import {MockTracker,integer,invalid} from "./test-mock.ts";
import {assertions,createAssertions,snapshot} from "./test-assertions.ts";
import {AsyncLocalStorage} from "./async-hooks.cjs";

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

type Options = {name?:string;fn?:Callback;plan?:number;only?:boolean; expectFailure?:boolean|string; concurrency?: number | boolean; skip?: string | boolean; todo?: string | boolean; timeout?: number; signal?: AbortSignal};
type Hook = Callback;
type Callback = (context: TestContext, done: (error?: Error) => void) => unknown;
type Input = string | Options | Callback;
type Description = {name: string; options: Options; callback: Callback | undefined};
type HookKind = "before" | "after" | "beforeEach" | "afterEach";
type Work = () => Promise<void>;

function unsupported(name: string): never {
  throw Object.assign(new Error("Unsupported test option: " + name), {code: "ENOTSUP"});
}
function parse(args: Input[]): Description {
  const callback = args.find(arg => typeof arg === "function");
  const name = args.find(arg => typeof arg === "string") || callback?.name || "<anonymous>";
  const options = args.find(arg => typeof arg === "object") ?? {};
  for (const key of Object.keys(options)) {
    if (!["name", "fn", "plan", "skip", "todo", "only", "expectFailure", "timeout", "signal", "concurrency"].includes(key)) unsupported(key);
  }
  const limit = options.concurrency;
  if (limit != null && typeof limit !== "boolean") {
    integer(limit,"options.concurrency",1);
    if (limit>0xffffffff) range("options.concurrency");
  }
  if (options.timeout!=null && options.timeout!==Infinity) delay(options.timeout,"options.timeout");
  if (options.fn!==undefined && typeof options.fn!=="function") invalid("options.fn","of type function",options.fn);
  if (options.plan!==undefined) integer(options.plan,"options.plan",0);
  return {callback:options.fn ?? callback, name:options.name ?? name, options};
}

function range(name:string):never {
  throw Object.assign(new RangeError("The value of "+name+" is out of range"),{code:"ERR_OUT_OF_RANGE"});
}
function delay(value:number,name:string) {
  if (typeof value!=="number") invalid(name,"of type number",value);
  if (!Number.isFinite(value) || value<0 || value>0x7fffffff) range(name);
}

const current = new AsyncLocalStorage();
const globals: Record<HookKind, Hook[]> = {before: [], after: [], beforeEach: [], afterEach: []};
let topLevel: Promise<void> = Promise.resolve();
let pending = 0;
let onlyTopLevel = false;
let registered = false;
let failure: {name: string, error: unknown} | undefined;

class TestContext {
  readonly name: string;
  readonly fullName: string;
  readonly attempt=0;
  passed=false;
  waitFor<T>(condition:()=>T|Promise<T>,options:{interval?:number;timeout?:number}={}) {
    if (typeof condition!=="function") invalid("condition","of type function",condition);
    if (!options || typeof options!=="object" || Array.isArray(options)) invalid("options","of type object",options);
    const {interval=50,timeout=1000}=options;
    delay(interval,"options.interval");
    delay(timeout,"options.timeout");
    return new Promise<T>((resolve,reject)=>{
      let stopped=false;
      let last:ErrorOptions|undefined;
      let retry:ReturnType<typeof setTimeout>|undefined;
      const deadline=scheduleDeadline(()=>{
        stopped=true;
        if (retry!==undefined) clearDeadline(retry);
        reject(new Error("waitFor() timed out",last));
      },timeout);
      const attempt=async()=>{
        try {
          const result=await condition();
          clearDeadline(deadline);
          resolve(result);
        } catch(cause) {
          last={cause};
          if (!stopped) retry=scheduleDeadline(attempt,interval);
        }
      };
      void attempt();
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
    if (this.#plan) throw Object.assign(new Error("cannot set plan more than once"),{code:"ERR_TEST_FAILURE"});
    integer(count,"count",0);
    if (!options || typeof options!=="object" || Array.isArray(options)) invalid("options","of type object",options);
    const {wait=false}=options;
    if (typeof wait!=="number" && typeof wait!=="boolean") invalid("options.wait","one of type boolean or number",wait);
    this.#plan={count,wait};
  }
  countAssertion() {
    if (!this.#plan) return;
    if (++this.#count>=this.#plan.count) this.#done?.();
  }
  async verifyPlan() {
    if (!this.#plan) return;
    const {count,wait}=this.#plan;
    if (this.#count<count && wait) {
      let timer: ReturnType<typeof setTimeout>|undefined;
      try {
        await new Promise<void>(resolve=>{
          this.#done=resolve;
          if (typeof wait==="number") timer=scheduleDeadline(resolve,wait);
        });
      } finally {
        if (timer!==undefined) clearDeadline(timer);
        this.#done=undefined;
      }
    }
    if (this.#count!==count) throw Object.assign(new Error(`plan expected ${count} assertions but received ${this.#count}`),{code:"ERR_TEST_FAILURE"});
  }
  readonly controller = new AbortController();
  readonly signal = this.controller.signal;
  readonly hooks: Record<HookKind, Hook[]> = {before: [], after: [], beforeEach: [], afterEach: []};
  readonly children: Promise<void>[] = [];
  readonly suite: boolean;
  readonly planned: Work[] = [];
  skipped = false;
  todoMode = false;
  constructor(name: string, suite: boolean, parent?: TestContext) {
    this.name = name;
    this.suite = suite;
    this.fullName = parent ? parent.fullName + " > " + name : name;
  }
  test = (...args: Input[]) => schedule(parse(args), false, this);
  before = (fn: Hook) => this.hooks.before.push(fn);
  after = (fn: Hook) => this.hooks.after.push(fn);
  beforeEach = (fn: Hook) => this.hooks.beforeEach.push(fn);
  afterEach = (fn: Hook) => this.hooks.afterEach.push(fn);
  skip() { this.skipped = true; }
  todo() { this.todoMode = true; }
  diagnostic(message: string) { console.log("# " + String(message)); }
}

async function invoke(body: Callback, context: TestContext, options: Options) {
  let timeout: ReturnType<typeof setTimeout> | undefined;
  const signal = options.signal;
  let abort: (() => void) | undefined;
  try {
    const completion = new Promise<void>((resolve, reject) => {
      abort = () => reject(Object.assign(new Error("Test cancelled"), {code: "ABORT_ERR"}));
      if (signal?.aborted) { abort(); return; }
      signal?.addEventListener("abort", abort, {once: true});
      if (options.timeout != null && options.timeout !== Infinity) {
        timeout = scheduleDeadline(() => reject(new Error("Test timed out")), options.timeout);
      }
      const callback = body.length >= 2;
      const result = body(context, error => error ? reject(error) : resolve());
      if (!callback) void Promise.resolve(result).then(() => resolve(), reject);
      else if (result instanceof Promise) {
        void result.catch(reject);
        reject(new Error("Cannot combine a callback and a Promise"));
      }
    });
    await completion;
  } finally {
    if (abort) signal?.removeEventListener("abort", abort);
    if (timeout !== undefined) clearDeadline(timeout);
  }
}

async function runHooks(hooks: Hook[], context: TestContext) {
  for (const hook of hooks) {
    if (hook.length === 2) await invoke(hook, context, {});
    else await (hook as (context: TestContext) => unknown)(context);
  }
}

async function execute(description: Description, suite: boolean, parent?: TestContext) {
  const {callback, name, options} = description;
  const context = new TestContext(name, suite, parent);
  if (options.skip || ((parent?.onlyChildren ?? onlyTopLevel) && !options.only)) {
    console.log("SKIP " + context.fullName);
    return;
  }
  if (options.plan!==undefined) context.plan(options.plan);
  const hooks = parent?.hooks ?? globals;
  let unexpectedPass=false;
  try {
    await current.run(context, async () => {
      let firstFailure: {error: unknown} | undefined;
      try {
        if (!suite) await current.run(parent,()=>runHooks(hooks.beforeEach, context));
        if (callback) await invoke(callback, context, options);
        await runHooks(context.hooks.before, context);
        const limit = options.concurrency === true ? context.planned.length : options.concurrency || 1;
        const queue = context.planned.values();
        const run = async () => { for (const child of queue) await child(); };
        const results = await Promise.allSettled(Array.from({length: Math.min(limit,context.planned.length)},run));
        for (const result of results) if (result.status === "rejected") throw result.reason;
        await Promise.all(context.children);
        await context.verifyPlan();
        context.passed=!options.expectFailure;
      } catch (error) {
        firstFailure = {error};
      } finally {
        context.controller.abort();
        try {
          await runHooks(context.hooks.after, context);
        } catch (error) {
          firstFailure ??= {error};
        }
        if (!suite) {
          try {
            await current.run(parent,()=>runHooks(hooks.afterEach, context));
          } catch (error) {
            firstFailure ??= {error};
          }
        }
      }
      if (firstFailure) throw firstFailure.error;
    });
    if (options.expectFailure && !context.skipped) {
      unexpectedPass=true;
      throw Object.assign(new Error("Expected test to fail"),{code:"ERR_TEST_FAILURE"});
    }
    const status = context.skipped ? "SKIP" : context.todoMode || options.todo ? "TODO" : "PASS";
    console.log(status + " " + context.fullName);
  } catch (error) {
    if (options.expectFailure && !unexpectedPass) {
      console.log("PASS " + context.fullName + " # EXPECTED FAILURE");
      return;
    }
    if (context.todoMode || options.todo) {
      console.log("TODO " + context.fullName);
      return;
    }
    console.error("FAIL " + context.fullName, String(error));
    throw error;
  } finally {
    context.mock.reset();
  }
}

let rootContext:TestContext|undefined;
function schedule(description: Description, suite: boolean, parent?: TestContext): Promise<void> {
  if (description.options.only) {
    if (parent) parent.onlyChildren=true;
    else onlyTopLevel=true;
  }
  parent?.countAssertion();
  const work = () => execute(description, suite, parent);
  if (parent?.suite) {
    parent.planned.push(work);
    return Promise.resolve();
  }
  if (parent) {
    const done = work();
    parent.children.push(done);
    return done;
  }
  if (!__CAVETTO_WEB__ && !registered) {
    registered = true;
    process.on("exit", () => {
      if (failure) throw new Error(failure.name + ": " + String(failure.error));
      if (pending) throw new Error("Unfinished top-level tests: " + pending);
    });
  }
  pending++;
  const done = topLevel.then(async () => {
    const root=rootContext ??= new TestContext("<root>",true);
    let failed = false;
    try {
      await runHooks(globals.before.splice(0), root);
      await work();
    } catch (error) {
      failed = true;
      throw error;
    } finally {
      if (pending===1) {
        try {
          await runHooks(globals.after.splice(0),root);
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
  return done;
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
function register(kind: HookKind) {
  return (fn: Hook) => {
    const parent = getTestContext();
    (parent?.hooks ?? globals)[kind].push(fn);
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
