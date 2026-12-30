// Spec: docs/specs/node-compat.md
import * as streams from "web-streams-polyfill";
import {inspect} from "node:util";
import {received} from "./argument-errors.ts";
import {cloneForPort} from "./blob-storage.ts";
import {WebControl, webControl} from "./web-stream-control.ts";

export {streams};

type Method = "getReader" | "values" | "cancel" | "getWriter" | "close" | "abort";

// finished() can observe a caller's lock without acquiring its own or
// consuming data. A released, still-open lock no longer observes the stream.
type Completion = {closed: Promise<void>; released: boolean};
const completions = new WeakMap<object, Completion>();
const locks = new WeakMap<object, Completion>();

export function trackWebLock(stream: object, lock: object, closed: Promise<void>) {
  const current = locks.get(lock);
  if (current && current === completions.get(stream)) return;
  const completion = {closed, released: false};
  completions.set(stream, completion);
  locks.set(lock, completion);
  const control = webControl(stream);
  if (control) void closed.then(() => control.complete(), () => {
    // A release rejects the reader's or writer's promise while the
    // underlying stream can remain open for a later lock owner.
    if (!completion.released) control.complete();
  });
}

export function webCompletion(stream: object) {
  const completion = completions.get(stream);
  if (!completion?.released) return completion;
}

function guardRelease(proto: object) {
  const getter = Object.getOwnPropertyDescriptor(proto, "closed")!.get!;
  const descriptor = Object.getOwnPropertyDescriptor(proto, "releaseLock")!;
  const {releaseLock} = {
    releaseLock(this: object) {
      const result = Reflect.apply(descriptor.value, this, []);
      const completion = locks.get(this);
      if (completion) {
        locks.delete(this);
        // Web Streams rejects the existing promise when releasing an open
        // lock. For a settled lock it replaces the promise, leaving the
        // captured one authoritative even for a same-turn error and release.
        completion.released = completion.closed === getter.call(this);
      }
      return result;
    },
  };
  Object.defineProperty(proto, "releaseLock", {...descriptor, value: releaseLock});
  return getter;
}

const readerClosed = guardRelease(streams.ReadableStreamDefaultReader.prototype);
const byobClosed = guardRelease(streams.ReadableStreamBYOBReader.prototype);
const writerClosed = guardRelease(streams.WritableStreamDefaultWriter.prototype);

// values() acquires its reader inside the provider. Observe its public
// results without claiming another lock or treating an early return as EOF.
const iterators = new WeakMap<object, WebControl>();
let guardedIterator = false;
function trackIterator(stream: object, iterator: object) {
  if (!guardedIterator) {
    const prototype = Object.getPrototypeOf(iterator);
    const {next, return: finish} = prototype;
    Object.assign(prototype, {
      next(this: object) {
        const result: Promise<IteratorResult<unknown>> = Reflect.apply(next, this, arguments);
        const control = iterators.get(this);
        if (control) void result.then(({done}) => {
          if (done) control.complete();
        }, () => control.complete());
        return result;
      },
      return(this: object, _value: unknown) {
        // A later next() can report done even if preventCancel kept the
        // source open. An already pending next() still observes real EOF.
        iterators.delete(this);
        return Reflect.apply(finish, this, arguments);
      },
    });
    guardedIterator = true;
  }
  const control = webControl(stream);
  if (control) iterators.set(iterator, control);
}

// The direct constructors bypass getReader()/getWriter(). Observe exactly
// the lock requested by the caller, including a derived class's super().
function observeLock<T extends typeof streams.ReadableStreamDefaultReader |
  typeof streams.ReadableStreamBYOBReader | typeof streams.WritableStreamDefaultWriter>(
  provider: T, closed: () => Promise<void>,
) {
  const ctor = new Proxy(provider, {
    construct(target, args: unknown[], newTarget) {
      const lock = Reflect.construct(target, args, newTarget);
      // Reflect.construct may have supplied an unrelated prototype. Do
      // not turn a successful construction into a leaked lock on failure.
      let promise: Promise<void>;
      try { promise = closed.call(lock); } catch { return lock; }
      trackWebLock(args[0] as object, lock, promise);
      return lock;
    },
  });
  Object.defineProperty(provider.prototype, "constructor", {value: ctor});
  return ctor;
}

export const lockConstructors = {
  ReadableStreamDefaultReader: observeLock(streams.ReadableStreamDefaultReader, readerClosed),
  ReadableStreamBYOBReader: observeLock(streams.ReadableStreamBYOBReader, byobClosed),
  WritableStreamDefaultWriter: observeLock(streams.WritableStreamDefaultWriter, writerClosed),
};

function readerOptions(key: "values" | "getReader", options: unknown) {
  if (options == null) return undefined;
  if (typeof options !== "object" && typeof options !== "function") {
    throw Object.assign(new TypeError('The "options" argument must be of type object. Received ' + received(options)),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
  if (key === "values") return {preventCancel: !!Reflect.get(options, "preventCancel")};
  const mode = Reflect.get(options, "mode");
  if (mode === undefined) return undefined;
  if (`${mode}` !== "byob") {
    throw Object.assign(new TypeError("The property 'options.mode' is invalid. Received " + inspect(mode)),
      {code: "ERR_INVALID_ARG_VALUE"});
  }
  return {mode: "byob"};
}

function guard(name: "ReadableStream" | "WritableStream", keys: Method[]): void {
  const proto = streams[name].prototype;
  const locked = Object.getOwnPropertyDescriptor(proto, "locked")!.get!;

  function isLocked(receiver: unknown): boolean {
    try {
      return locked.call(receiver);
    } catch {
      throw Object.assign(new TypeError('Value of "this" must be of type ' + name), {code: "ERR_INVALID_THIS"});
    }
  }

  for (const key of keys) {
    const descriptor = Object.getOwnPropertyDescriptor(proto, key)!;
    const original = descriptor.value;
    const asynchronous = key === "cancel" || key === "abort" || key === "close";
    const value = {
      [key](this: unknown, ...args: unknown[]) {
        try {
          let busy = isLocked(this);
          if ((key === "getReader" || key === "values") && args[0] != null) {
            // Validate the receiver first. A getter or mode conversion can
            // acquire or release a lock, so pass only normalized options on.
            args[0] = readerOptions(key, args[0]);
            busy = isLocked(this);
          }
          if (busy) {
            throw Object.assign(new TypeError("Invalid state: " + name + " is locked"), {code: "ERR_INVALID_STATE"});
          }
          const result = Reflect.apply(original, this, args);
          if (asynchronous) {
            const control = webControl(this as object);
            if (control) void (result as Promise<void>).then(() => control.complete(), () => {
              // cancel closes a readable before invoking the source. A
              // rejected close on an already-closing writer proves nothing.
              if (key === "cancel") control.complete();
            });
          }
          if (key === "values") trackIterator(this as object, result as object);
          if (key === "getReader" || key === "getWriter") {
            const closed = key === "getWriter" ? writerClosed : args[0] ? byobClosed : readerClosed;
            trackWebLock(this as object, result as object, closed.call(result));
          }
          return result;
        } catch (error) {
          if (asynchronous) return Promise.reject(error);
          throw error;
        }
      },
    }[key];
    Object.defineProperty(value, "length", {value: original.length, configurable: true});
    Object.defineProperty(proto, key, {...descriptor, value});
    // Preserve the alias without intercepting iterator overrides on instances.
    if (key === "values") Object.defineProperty(proto, Symbol.asyncIterator, {value});
  }
}

guard("ReadableStream", ["values", "getReader", "cancel"]);
guard("WritableStream", ["getWriter", "abort", "close"]);

// pipeTo() uses an internal reader. Its fulfillment confirms source EOF
// even with preventClose. Rejection can leave either side open.
const pipe = streams.ReadableStream.prototype.pipeTo;
const {pipeTo} = {
  pipeTo(this: object, destination: object) {
    const sink = webControl(destination);
    const options: unknown = arguments[1];
    let closes = options == null;
    if (sink && options != null && (typeof options === "object" || typeof options === "function")) {
      // Let the provider validate the receiver and request each Web IDL
      // member in order. Capture its preventClose read without repeating
      // accessors, mutating frozen options or changing their receiver.
      const dictionary = Object.create(null);
      for (const key of ["preventAbort", "preventCancel", "preventClose", "signal"]) {
        Object.defineProperty(dictionary, key, {get() {
          const value = Reflect.get(options, key, options);
          if (key === "preventClose") closes = !value;
          return value;
        }});
      }
      arguments[1] = dictionary;
    }
    const result: Promise<void> = Reflect.apply(pipe, this, arguments);
    const source = webControl(this);
    if (source || (sink && closes)) void result.then(() => {
      source?.complete();
      if (closes) sink?.complete();
    }, () => {});
    return result;
  },
};
Object.defineProperty(streams.ReadableStream.prototype, "pipeTo", {value: pipeTo});

const readableLocked = Object.getOwnPropertyDescriptor(streams.ReadableStream.prototype, "locked")!.get!;
const writableLocked = Object.getOwnPropertyDescriptor(streams.WritableStream.prototype, "locked")!.get!;

function pipeMember(member: "readable" | "writable", value: unknown): asserts value is object {
  const readable = member === "readable";
  try { (readable ? readableLocked : writableLocked).call(value); }
  catch {
    const type = readable ? "ReadableStream" : "WritableStream";
    throw Object.assign(new TypeError('The "transform.' + member + '" property must be an instance of ' +
      type + '. Received ' + received(value)), {code: "ERR_INVALID_ARG_TYPE"});
  }
}

// The provider's pipeThrough hides its pump promise. Use the same public
// pipeTo operation so a successful pump retires both observed controls.
// Validate synchronously and preserve the identity of the caller's output.
const {pipeThrough} = {
  pipeThrough(this: object, transform: {readable?: unknown; writable?: unknown} | null) {
    try { readableLocked.call(this); }
    catch {
      throw Object.assign(new TypeError('Value of "this" must be of type ReadableStream'), {code: "ERR_INVALID_THIS"});
    }
    const readable = transform?.readable;
    pipeMember("readable", readable);
    const writable = transform?.writable;
    pipeMember("writable", writable);
    const options: streams.StreamPipeOptions | null | undefined = arguments[1];
    if (options != null && typeof options !== "object" && typeof options !== "function") {
      throw Object.assign(new TypeError('The "options" argument must be of type object. Received ' + received(options)),
        {code: "ERR_INVALID_ARG_TYPE"});
    }
    const preventAbort = options?.preventAbort;
    const preventCancel = options?.preventCancel;
    const preventClose = options?.preventClose;
    const signal = options?.signal;
    if (signal !== undefined && (!signal || typeof signal !== "object" || !("aborted" in signal))) {
      throw Object.assign(new TypeError('The "options.signal" property must be an instance of AbortSignal. Received ' +
        received(signal)), {code: "ERR_INVALID_ARG_TYPE"});
    }
    // Any of the preceding getters may have changed either lock.
    if (readableLocked.call(this)) {
      throw Object.assign(new TypeError("Invalid state: The ReadableStream is locked"), {code: "ERR_INVALID_STATE"});
    }
    if (writableLocked.call(writable)) {
      throw Object.assign(new TypeError("Invalid state: The WritableStream is locked"), {code: "ERR_INVALID_STATE"});
    }
    const pump: Promise<void> = Reflect.apply(pipeTo, this, [writable, {preventAbort, preventCancel, preventClose, signal}]);
    void pump.catch(() => {});
    return readable;
  },
};
Object.defineProperty(streams.ReadableStream.prototype, "pipeThrough", {value: pipeThrough});

const tee = streams.ReadableStream.prototype.tee;
const releaseByob = streams.ReadableStreamBYOBReader.prototype.releaseLock;

// A byte stream's own tee already copies bytes and supports BYOB on both
// branches. Check the mode without consuming any data or inspecting slots.
function byteSource(stream: streams.ReadableStream<unknown>) {
  let reader: streams.ReadableStreamBYOBReader;
  try {
    reader = new streams.ReadableStreamBYOBReader(stream as streams.ReadableStream<Uint8Array>);
  } catch (error) {
    if (error instanceof TypeError) return false;
    throw error;
  }
  releaseByob.call(reader);
  return true;
}

export function ReadableStreamTee<T>(stream: streams.ReadableStream<T>, cloneForBranch2 = false) {
  let locked: boolean;
  try { locked = readableLocked.call(stream); }
  catch {
    throw Object.assign(new TypeError('The "stream" argument must be an instance of ReadableStream. Received ' + received(stream)),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
  if (typeof cloneForBranch2 !== "boolean") {
    throw Object.assign(new TypeError('The "cloneForBranch2" argument must be of type boolean. Received ' + received(cloneForBranch2)),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
  if (locked) {
    throw Object.assign(new TypeError("Invalid state: ReadableStream is locked"), {code: "ERR_INVALID_STATE"});
  }
  if (!cloneForBranch2 || byteSource(stream)) return tee.call(stream);

  const reader = new streams.ReadableStreamDefaultReader(stream);
  trackWebLock(stream, reader, reader.closed);
  const outputs: (streams.ReadableStreamDefaultController<T> | undefined)[] = [];
  const controls: WebControl[] = [];
  const reasons: unknown[] = [];
  let cancellations = 0;
  let supplied = false;
  let reading = false;
  let finished = false;
  let settle!: (result?: Promise<void>) => void;
  const canceled = new Promise<void>(resolve => { settle = resolve; });

  function end(reason: "close" | "error" | "cloneError", error?: unknown) {
    if (finished) return;
    finished = true;
    for (const [index, output] of outputs.entries()) {
      if (reason === "close") output?.close();
      else output?.error(error);
      // Closing with queued chunks leaves the branch readable until EOF.
      if (reason !== "close" || !supplied) controls[index]!.complete();
    }
    if (reason !== "cloneError") return settle();
    // A failed copy leaves no consumer for the source. Report the original
    // error on both live outputs and let any prior cancellation wait for
    // upstream cleanup. With no cancel caller, handle cleanup failure here.
    const cleanup = reader.cancel(error);
    settle(cancellations ? cleanup : cleanup.catch(() => {}));
  }

  function pull() {
    if (reading || finished) return;
    reading = true;
    void reader.read().then(({done, value}) => {
      if (finished) return;
      if (done) return process.nextTick(end, "close");
      reading = false;
      try {
        // Clone before either consumer can mutate the chunk. The canceled
        // second branch no longer needs a copy.
        const second = outputs[1] ? cloneForPort(value, []) : value;
        outputs[0]?.enqueue(value);
        outputs[1]?.enqueue(second);
        supplied = true;
      } catch (error) {
        end("cloneError", error);
      }
    }, error => end("error", error));
  }

  function branch(index: 0 | 1) {
    function retire() {
      outputs[index] = undefined;
      control.complete();
      if (!outputs[0] && !outputs[1] && !finished) {
        finished = true;
        // A signal errors just this branch. Only two explicit cancels
        // authorize a cancellation of the original source.
        settle(cancellations === 2 ? reader.cancel(reasons) : undefined);
      }
    }
    const control = new WebControl(error => {
      outputs[index]?.error(error);
      retire();
    });
    controls[index] = control;
    return control.bind(new streams.ReadableStream<T>({
      start(controller) { outputs[index] = controller; },
      pull,
      cancel(reason) {
        reasons[index] = reason;
        cancellations++;
        retire();
        return canceled;
      },
    }));
  }
  void reader.closed.catch(error => end("error", error));
  return [branch(0), branch(1)];
}
