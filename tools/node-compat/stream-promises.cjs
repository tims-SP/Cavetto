// Spec: docs/specs/node-compat.md
// Install once in each application or ordinary Worker. readable-stream's
// public promisify hooks look up these functions on the same exports object.
const stream = require("stream");
const promises = require("stream/promises");
const {pipeline: submit, finished} = promises;
const {pipeline: callbackPipeline, finished: callbackFinished, Readable, Stream} = stream;
const state = require("readable-stream/lib/internal/streams/utils.js");
const {watchAbort} = require("./event-abort-listener.ts");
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

function pipeline(...args) {
  return new Promise((resolve, reject) => {
    const tail = optionsTail(args[args.length - 1]) ? args.pop() : undefined;
    const options = tail ? {signal: tail.signal, end: tail.end} : undefined;
    const stages = args.length === 1 && Array.isArray(args[0]) ? args[0] : args;
    if (stages.length > 1 && options) validateSignal(options.signal);
    checkTargets(stages);
    const last = stages.length - 1;
    if (last <= 0 || typeof stages[last] !== "function") {
      resolve(options ? submit(stages, options) : submit(...args));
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
    resolve(submit(copy, options));
  });
}

// The provider treats end() as completion even while _write or _final still
// owns a callback. Keep this narrow wait on the writable side event-driven.
function waitForFinish(target, signal, errors, closing, writeDone, done) {
  const watchAborted = !closing && typeof target.aborted === "boolean";
  let removeAbort, early, installingSignal = false, detached = false;
  function releaseSignal() {
    const remove = removeAbort;
    removeAbort = undefined;
    remove?.();
  }
  function cleanup() {
    if (detached) return;
    detached = true;
    done = undefined;
    // A throwing removal hook must not strand the other subscriptions.
    let failure;
    function remove(event, listener) {
      try { target.removeListener(event, listener); }
      catch (error) { failure ??= {error}; }
    }
    if (watchAborted) remove("aborted", close);
    remove("finish", finish);
    remove("end", end);
    if (errors) remove("error", onError);
    remove("close", close);
    try { releaseSignal(); }
    catch (error) { failure ??= {error}; }
    if (failure) throw failure.error;
  }
  function settle(error, cancelled = false) {
    if (!done) return;
    // Stream events settle synchronously, even inside a newListener hook.
    // Only a signal subscription must wait for its remover to be returned.
    if (installingSignal) { early ??= {error, cancelled}; return; }
    const notify = done;
    done = undefined;
    // Normal completion leaves the stream listeners in place until cleanup.
    try {
      if (cancelled) cleanup();
      else releaseSignal();
    } catch (failure) { error ??= failure; }
    Reflect.apply(notify, target, error ? [error] : []);
  }
  const onError = error => settle(error);
  const finish = () => {
    if (!done) return;
    writeDone = true;
    if (target.destroyed) closing = false;
    if (!closing || target.readable) settle();
  };
  const end = () => {
    if (!done) return;
    if (target.destroyed) closing = false;
    // Only finish can advance the writable snapshot taken at registration.
    if (!closing && writeDone) settle();
  };
  const close = () => {
    if (done) settle(streamError(target, !writeDone && !state.isWritableFinished(target, false)));
  };
  const abort = () => {
    if (!done || early) return;
    let reason;
    try { reason = signal.reason; } catch (error) { return settle(error || abortError(error), true); }
    settle(abortError(reason), true);
  };
  try {
    if (watchAborted) target.on("aborted", close);
    target.on("end", end);
    target.on("finish", finish);
    if (errors) target.on("error", onError);
    target.on("close", close);
    if (signal && done) {
      installingSignal = true;
      removeAbort = watchAbort(signal, abort);
      if (!early && signal.aborted) abort();
    }
  } catch (error) {
    const notify = done;
    try { cleanup(); } catch { /* Preserve the registration error. */ }
    if (early) Reflect.apply(notify, target, early.error ? [early.error] : []);
    throw error;
  }
  installingSignal = false;
  if (early) settle(early.error, early.cancelled);
  return cleanup;
}

function streamError(target, premature) {
  const error = state.isWritableErrored(target) || state.isReadableErrored(target);
  if (error && typeof error !== "boolean") return error;
  if (premature) return Object.assign(new Error("Premature close"), {code: "ERR_STREAM_PREMATURE_CLOSE"});
}

function observeNode(target, options, done) {
  // Keep argument errors, HTTP request handling and legacy streams with
  // readable-stream. Ordinary active streams use its original observer too.
  if (typeof done !== "function" || !(target instanceof Stream) ||
      (options != null && (typeof options !== "object" || Array.isArray(options))) ||
      !(target._readableState || target._writableState) || target.req || target.setHeader) {
    return callbackFinished(target, options, done);
  }
  const signal = options?.signal;
  validateSignal(signal);
  const reads = state.isReadableNodeStream(target), writes = state.isWritableNodeStream(target);
  const readable = options?.readable ?? reads, writable = options?.writable ?? writes;
  const closing = state.willEmitClose(target) && reads === readable && writes === writable;
  const closed = state.isClosed(target);
  const failed = target._readableState?.errorEmitted || target._writableState?.errorEmitted;
  const readDone = state.isReadableFinished(target, false);
  const writeDone = state.isWritableFinished(target, false);
  const ending = !readable && (!closing || state.isReadable(target)) &&
    (writeDone || state.isWritable(target) === false);
  const pending = ending && target._writableState?.pendingcb > 0;
  const ended = !writable && (!closing || state.isWritable(target)) &&
    (readDone || state.isReadable(target) === false);
  const complete = closed || (failed ? !closing : (ending && !pending) || ended);
  if (!complete && !signal?.aborted) {
    if (pending && !failed && writable) {
      return waitForFinish(target, signal, options?.error !== false, closing, writeDone, done);
    }
    return callbackFinished(target, {signal, readable, writable, error: options?.error}, done);
  }
  // Snapshot the result now. A synchronous event before the next tick must
  // not replace a prior close or cancellation.
  const premature = closed && ((readable && !readDone && state.isReadableNodeStream(target, true)) ||
    (writable && !writeDone));
  const error = complete ? streamError(target, premature) : abortError(signal.reason);
  const guard = complete && options?.error !== false ? () => {} : undefined;
  if (guard) target.on("error", guard);
  process.nextTick(() => { if (done) Reflect.apply(done, target, error ? [error] : []); });
  return () => {
    done = undefined;
    if (guard) target.removeListener("error", guard);
  };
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
  const then = Function.prototype.call.bind(Promise.prototype.then);
  const {webControl} = require("./web-stream-control.ts");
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
        // The old lock rejected on release. Its replacement owns EOF.
        observeOwner();
      });
    }
    function observeOwner() {
      const current = webCompletion(target);
      if (current) return follow(current);
      // finished(web) commonly precedes getReader()/getWriter() in the
      // same turn. Give the caller that turn without locking or reading.
      queueMicrotask(() => {
        if (!done) return;
        const next = webCompletion(target);
        if (next) return follow(next);
        const terminal = webControl(target)?.terminal;
        finish(terminal ? terminal.reason : unavailable());
      });
    }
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
    if (done) observeOwner();
    return cleanup;
  }

  expose("finished", function finished(target, options, done) {
    const subscribe = isWebTarget(target) ? observe : observeNode;
    if (arguments.length === 2) return subscribe(target, undefined, options);
    return subscribe(target, options, done);
  }, function finishedPromise(target, options) {
    const webTarget = isWebTarget(target);
    const cleanup = options?.cleanup;
    if (cleanup && typeof cleanup !== "boolean") invalidStreamArgument("cleanup", cleanup, "of type boolean");
    return new Promise((resolve, reject) => {
      if (webTarget) return observe(target, options, error => error ? reject(error) : resolve());
      let detach, early;
      function complete(error) {
        if (cleanup) {
          if (!detach) { early ??= {error}; return; }
          try { detach(); }
          catch (failure) { return reject(error || failure); }
        }
        if (error) reject(error);
        else resolve();
      }
      try { detach = observeNode(target, options, complete); }
      catch (failure) {
        // cleanup:true may have deferred an earlier stream error until detach.
        throw early?.error || failure;
      }
      if (early) complete(early.error);
    });
  });
}
installWebMethods();
Object.defineProperty(stream, "promises", {value: promises});
module.exports = promises;
