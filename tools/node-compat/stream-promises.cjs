// Spec: docs/specs/node-compat.md
// Install once in each application or ordinary Worker. readable-stream's
// public promisify hooks look up these functions on the same exports object.
const stream = require("stream");
const promises = require("stream/promises");
const {pipeline: submit, finished} = promises;
const {pipeline: callbackPipeline, Readable, Stream} = stream;
const {abortError, invalidStreamArgument} = require("./web-readable.ts");
const web = require("web-streams-polyfill");
const writableOf = Object.getOwnPropertyDescriptor(web.TransformStream.prototype, "writable").get;
const writerLocked = Object.getOwnPropertyDescriptor(web.WritableStream.prototype, "locked").get;

function validateSignal(signal) {
  if (signal !== undefined && (!signal || typeof signal !== "object" || !("aborted" in signal))) {
    invalidStreamArgument("options.signal", signal, "an instance of AbortSignal");
  }
}

// The provider acquires Web writers outside its asynchronous pump's error
// handler. Detect unavailable targets before starting any source or reader.
function checkTargets(stages, count = stages.length) {
  if (count < 2) return;
  let previous = Object.getOwnPropertyDescriptor(stages, 0)?.value;
  let claimed;
  for (let i = 1; i < count; ++i) {
    // Only inspect stable entries. The provider must be the sole caller of
    // user getters on an array or a custom readable/writable pair.
    const stage = Object.getOwnPropertyDescriptor(stages, i)?.value;
    if (previous instanceof Stream && (stage?.closed || stage?.destroyed)) {
      throw Object.assign(new Error("Cannot pipe to a closed or destroyed stream"), {code: "ERR_STREAM_UNABLE_TO_PIPE"});
    }
    previous = stage;
    if (!stage || typeof stage !== "object") continue;
    if (stage instanceof web.ReadableStream) {
      throw Object.assign(new TypeError("A Web destination must be writable"), {code: "ERR_INVALID_ARG_TYPE"});
    }
    const sink = stage instanceof web.WritableStream ? stage :
      stage instanceof web.TransformStream ? writableOf.call(stage) :
      Object.getOwnPropertyDescriptor(stage, "writable")?.value;
    if (!(sink instanceof web.WritableStream)) continue;
    if (writerLocked.call(sink) || claimed?.has(sink)) {
      throw Object.assign(new TypeError("Invalid state: WritableStream is locked"), {code: "ERR_INVALID_STATE"});
    }
    (claimed ??= new Set()).add(sink);
  }
}

function optionsTail(value) {
  return value !== null && typeof value === "object" &&
    !(Symbol.iterator in value || Symbol.asyncIterator in value ||
      "write" in value || "pipe" in value || "getWriter" in value ||
      "getReader" in value || ("readable" in value && "writable" in value));
}

function consumeDestination(destination) {
  return (source, context) => {
    const result = destination(source, context);
    // Keep promises, thenables and invalid returns with the provider. In
    // particular, do not evaluate a then getter before the actual pipeline.
    if (!result || typeof result !== "object" || "then" in result) return result;
    let output = result;
    if (!(Symbol.asyncIterator in result) && "readable" in result && "writable" in result) {
      output = result.readable;
    }
    if (!output || typeof output !== "object" || !(Symbol.asyncIterator in output)) return result;
    // The promise API owns the destination's output. A bounded Readable
    // drives iteration and closes the iterator on cancellation or failure.
    const drain = Readable.from(output, {signal: context.signal});
    const completion = finished(drain, {cleanup: true});
    drain.resume();
    return completion;
  };
}

function submitWithOptions(stages, {signal, end}) {
  // Read the option getters only once. The provider wires the signal to
  // every stage, but its pipeline AbortError omits the caller's reason.
  const request = submit(stages, {signal, end});
  if (!signal) return request;
  return request.catch(error => {
    if (signal.aborted && error instanceof Error && !("cause" in error) &&
        Object.getOwnPropertyDescriptor(error, "code")?.value === "ABORT_ERR" &&
        Object.getOwnPropertyDescriptor(error, "name")?.value === "AbortError") {
      const reason = signal.reason;
      if (reason !== error) {
        Reflect.defineProperty(error, "cause", {value: reason, writable: true, configurable: true});
      }
    }
    throw error;
  });
}

function pipeline(...args) {
  return new Promise((resolve, reject) => {
    const tail = optionsTail(args[args.length - 1]) ? args.pop() : undefined;
    const options = tail ? {signal: tail.signal, end: tail.end} : undefined;
    const stages = args.length === 1 && Array.isArray(args[0]) ? args[0] : args;
    if (stages.length > 1 && options) validateSignal(options.signal);
    checkTargets(stages);
    const last = stages.length - 1;
    if (last <= 0 || typeof stages[last] !== "function") {
      resolve(options ? submitWithOptions(stages, options) : submit(...args));
      return;
    }

    if (!options) {
      // Node 24 resumes the otherwise inaccessible proxy returned by a
      // terminal function. This also preserves its resolved return value.
      const sink = callbackPipeline(...args, (error, value) => error ? reject(error) : resolve(value));
      if (sink.readable) sink.resume();
      return;
    }

    // Copy the caller's array before replacing just its terminal function.
    const copy = Array.prototype.slice.call(stages);
    copy[last] = consumeDestination(copy[last]);
    resolve(submitWithOptions(copy, options));
  });
}

function installWebMethods() {
  const callback = function pipeline(...args) {
    if (typeof args[args.length - 1] === "function") {
      if (args.length === 2 && Array.isArray(args[0])) checkTargets(args[0]);
      else checkTargets(args, args.length - 1);
    }
    return callbackPipeline(...args);
  };
  function expose(name, fn, asPromise) {
    promises[name] = asPromise;
    Object.defineProperty(fn, Symbol.for("nodejs.util.promisify.custom"), {
      enumerable: true, get: () => promises[name],
    });
    stream.Stream[name] = stream[name] = fn;
  }
  expose("pipeline", callback, pipeline);
  const {webCompletion} = require("./web-streams.ts");
  const {watchAbort} = require("./event-abort-listener.ts");
  const then = Function.prototype.call.bind(Promise.prototype.then);
  const {webControl} = require("./web-stream-control.ts");
  const callbackFinished = stream.finished;
  const isWebTarget = target => target instanceof web.ReadableStream || target instanceof web.WritableStream;
  const unavailable = () => Object.assign(new Error("Web stream has no observed reader or writer"), {code: "ENOTSUP"});

  const originalAbort = stream.addAbortSignal;
  stream.Stream.addAbortSignal = stream.addAbortSignal = function addAbortSignal(signal, target) {
    if (!isWebTarget(target) && !(target instanceof web.TransformStream)) {
      return Reflect.apply(originalAbort, this, arguments);
    }
    if (!signal || typeof signal !== "object" || !("aborted" in signal)) {
      invalidStreamArgument("signal", signal, "an instance of AbortSignal");
    }
    const control = webControl(target);
    if (!control) throw Object.assign(new Error("No public Web stream controller is available"), {code: "ENOTSUP"});
    control.subscribe(signal, abortError);
    return target;
  };

  function observe(target, options, done) {
    if (options != null && (typeof options !== "object" || Array.isArray(options))) {
      invalidStreamArgument("options", options);
    }
    if (typeof done !== "function") invalidStreamArgument("callback", done, "of type function");
    const signal = options?.signal;
    let remove;
    function cleanup() {
      const detach = remove;
      done = remove = undefined;
      detach?.();
    }
    function settle(...args) {
      if (!done) return;
      const notify = done;
      // Mark settled before user removal hooks can re-enter. A cleanup
      // failure cannot strand the waiter or hide the original stream error.
      try { cleanup(); }
      catch (error) { args[0] ??= error; }
      Reflect.apply(notify, target, args);
    }
    validateSignal(signal);
    // A pre-aborted wait needs no reader or writer and must not leave a
    // subscription behind when this stream has no completion notification.
    let installing = false, interrupted = false;
    function notifyAbort() {
      let reason;
      try { reason = signal.reason; }
      catch (error) { return settle(error || abortError(error)); }
      settle(abortError(reason));
    }
    function abort() {
      if (!done || interrupted) return;
      interrupted = true;
      if (!installing) notifyAbort();
    }
    if (signal?.aborted) {
      process.nextTick(abort);
      return cleanup;
    }
    const finish = value => process.nextTick(settle, value);
    function follow(completion) {
      then(completion.closed, finish, error => {
        if (!done) return;
        if (!completion.released) return finish(error);
        // A lock handoff is not a stream error. Observe its replacement, or
        // report that there is no longer a public completion source.
        const next = webCompletion(target);
        if (next) follow(next);
        else finish(unavailable());
      });
    }
    const completion = webCompletion(target);
    if (!completion) throw unavailable();
    if (signal) {
      installing = true;
      try {
        remove = watchAbort(signal, abort);
        if (!interrupted && signal.aborted) abort();
      } catch (error) {
        try { cleanup(); } catch { /* Preserve the registration error. */ }
        throw error;
      } finally { installing = false; }
      if (interrupted) notifyAbort();
    }
    if (done) follow(completion);
    return cleanup;
  }

  expose("finished", function finished(target, options, done) {
    if (!isWebTarget(target)) return Reflect.apply(callbackFinished, this, arguments);
    if (arguments.length === 2) return observe(target, undefined, options);
    return observe(target, options, done);
  }, function finishedPromise(target, options) {
    if (!isWebTarget(target)) return finished(target, options);
    const cleanup = options?.cleanup;
    if (cleanup && typeof cleanup !== "boolean") invalidStreamArgument("cleanup", cleanup, "of type boolean");
    return new Promise((resolve, reject) => {
      observe(target, options, error => error ? reject(error) : resolve());
    });
  });
}
installWebMethods();
Object.defineProperty(stream, "promises", {value: promises});
module.exports = promises;
