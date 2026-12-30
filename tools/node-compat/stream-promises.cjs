// Spec: docs/specs/node-compat.md
// Install once in each application or ordinary Worker. readable-stream's
// public promisify hooks look up these functions on the same exports object.
const stream = require("stream");
const promises = require("stream/promises");
const {pipeline: submit, finished} = promises;
const {pipeline: callbackPipeline, Readable} = stream;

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
    const options = optionsTail(args[args.length - 1]) ? args.pop() : undefined;
    const stages = args.length === 1 && Array.isArray(args[0]) ? args[0] : args;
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

promises.pipeline = pipeline;
Object.defineProperty(stream, "promises", {value: promises});
module.exports = promises;
