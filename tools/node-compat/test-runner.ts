// Spec: docs/specs/node-compat.md
// Run already-bundled tests in the current realm. No file discovery or process spawning.
import {strict as assert} from "node:assert";
import {AsyncLocalStorage} from "./async-hooks.cjs";

declare const __CAVETTO_WEB__: boolean;

type Options = {concurrency?: number | boolean; skip?: string | boolean; todo?: string | boolean; timeout?: number; signal?: AbortSignal};
type Hook = (context: TestContext) => unknown;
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
    if (!["skip", "todo", "timeout", "signal", "concurrency"].includes(key)) unsupported(key);
  }
  const limit = options.concurrency;
  if (limit !== undefined && typeof limit !== "boolean" && !(Number.isInteger(limit) && limit > 0)) {
    throw Object.assign(new RangeError("Invalid concurrency"), {code:"ERR_OUT_OF_RANGE"});
  }
  return {callback, name, options};
}

const current = new AsyncLocalStorage();
const globals: Record<HookKind, Hook[]> = {before: [], after: [], beforeEach: [], afterEach: []};
let topLevel: Promise<void> = Promise.resolve();
let pending = 0;
let registered = false;
let failure: {name: string, error: unknown} | undefined;

class TestContext {
  readonly name: string;
  readonly fullName: string;
  readonly assert = assert;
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
      if (options.timeout !== undefined && options.timeout !== Infinity) {
        timeout = setTimeout(() => reject(new Error("Test timed out")), options.timeout);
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
    if (timeout !== undefined) clearTimeout(timeout);
  }
}

async function runHooks(hooks: Hook[], context: TestContext) {
  for (const hook of hooks) await hook(context);
}

async function execute(description: Description, suite: boolean, parent?: TestContext) {
  const {callback, name, options} = description;
  const context = new TestContext(name, suite, parent);
  if (options.skip || !callback) {
    console.log("SKIP " + context.fullName);
    return;
  }
  const hooks = parent?.hooks ?? globals;
  try {
    await current.run(context, async () => {
      try {
        if (!suite) await runHooks(hooks.beforeEach, context);
        await invoke(callback, context, options);
        await runHooks(context.hooks.before, context);
        const limit = options.concurrency === true ? context.planned.length : options.concurrency || 1;
        const queue = context.planned.values();
        const run = async () => { for (const child of queue) await child(); };
        const results = await Promise.allSettled(Array.from({length: Math.min(limit,context.planned.length)},run));
        for (const result of results) if (result.status === "rejected") throw result.reason;
        await Promise.all(context.children);
      } finally {
        context.controller.abort();
        await runHooks(context.hooks.after, context);
        if (!suite) await runHooks(hooks.afterEach, context);
      }
    });
    const status = context.skipped ? "SKIP" : context.todoMode || options.todo ? "TODO" : "PASS";
    console.log(status + " " + context.fullName);
  } catch (error) {
    if (context.todoMode || options.todo) {
      console.log("TODO " + context.fullName);
      return;
    }
    console.error("FAIL " + context.fullName, String(error));
    throw error;
  }
}

function schedule(description: Description, suite: boolean, parent?: TestContext): Promise<void> {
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
    await runHooks(globals.before.splice(0), new TestContext("root", true));
    await work();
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
  });
  function startWith(key: "skip" | "todo", args: Input[]) {
    const item = parse(args);
    item.options = {...item.options, [key]: true};
    return schedule(item, suite, getTestContext());
  }
}

function getTestContext(): TestContext | undefined { return current.getStore(); }
function register(kind: HookKind) {
  return (fn: Hook) => {
    const parent = getTestContext();
    if (!parent && kind === "after") unsupported("process-level after");
    (parent?.hooks ?? globals)[kind].push(fn);
  };
}
const test = define(false);
const suite = define(true);
export const runner = Object.assign(test, {
  test, it: test, suite, describe: suite, getTestContext,
  before: register("before"), beforeEach: register("beforeEach"),
  after: register("after"), afterEach: register("afterEach"),
  run: () => unsupported("file discovery"),
});
