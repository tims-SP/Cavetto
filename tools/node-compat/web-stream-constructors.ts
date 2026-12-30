// Spec: docs/specs/node-compat.md
import * as streams from "web-streams-polyfill";
import {WebControl} from "./web-stream-control.ts";

type State = {control: WebControl; supplied: boolean; pending: boolean; failed?: {reason: unknown}};
const controllers = new WeakMap<object, State>();

// Observe only the public controller operations. A readable close can
// leave queued chunks, and a writable error can wait for an in-flight
// operation. In those cases the reader/writer still owns the completion.
function observe(proto: object, key: "enqueue" | "close" | "error") {
  const descriptor = Object.getOwnPropertyDescriptor(proto, key)!;
  const desiredSize = key === "error" ? Object.getOwnPropertyDescriptor(proto, "desiredSize")?.get : undefined;
  const method = {
    forward(this: object, ...args: unknown[]) {
      const state = controllers.get(this);
      const readable = state && desiredSize && desiredSize.call(this) !== null;
      const result = Reflect.apply(descriptor.value, this, args);
      if (state) {
        if (key === "enqueue") state.supplied = true;
        else if (key === "close") {
          if (!state.supplied) state.control.settle();
        } else if (state.pending) state.failed ??= {reason: args[0]};
        // A readable controller's error() is a no-op after close or an
        // earlier error. Only the transition to null identifies its cause.
        else if (readable && desiredSize!.call(this) === null) state.control.settle(args[0]);
        else state.control.complete();
      }
      return result;
    },
  }.forward;
  Object.defineProperties(method, {
    name: {value: key, configurable: true},
    length: {value: descriptor.value.length, configurable: true},
  });
  Object.defineProperty(proto, key, {...descriptor, value: method});
  return method;
}

for (const {prototype} of [streams.ReadableByteStreamController, streams.ReadableStreamDefaultController]) {
  observe(prototype, "enqueue");
  observe(prototype, "close");
}
observe(streams.ReadableByteStreamController.prototype, "error");
const failReadable = observe(streams.ReadableStreamDefaultController.prototype, "error");
const failWritable = observe(streams.WritableStreamDefaultController.prototype, "error");

function object(value: unknown): value is object {
  return value !== null && (typeof value === "object" || typeof value === "function");
}

function expose<T extends typeof streams.ReadableStream | typeof streams.WritableStream>(
  provider: T, writable: boolean,
) {
  const methods = writable ? ["start", "write", "close", "abort"] : ["start", "pull", "cancel"];
  const fail = writable ? failWritable : failReadable;
  const ctor = new Proxy(provider, {
    construct(target, args: unknown[], newTarget) {
      const source = args[0] === undefined ? {} : args[0];
      if (!object(source)) return Reflect.construct(target, args, newTarget);
      let state: State;
      // A separate dictionary also works with frozen sources. Let the
      // provider request and validate members in its original Web IDL order.
      const dictionary = Object.create(null);
      for (const key of writable ? [...methods, "type"] : [...methods, "type", "autoAllocateChunkSize"]) {
        Object.defineProperty(dictionary, key, {get() {
          const callback = Reflect.get(source, key, source);
          if (!methods.includes(key)) return callback;
          if (typeof callback !== "function" &&
            !(callback === undefined && (key === "start" || key === "cancel" || key === "abort"))) return callback;
          return (...values: unknown[]) => {
            if (key === "start") {
              const controller = values[0] as object;
              const bytes = !writable && controller instanceof streams.ReadableByteStreamController;
              const control = new WebControl(bytes ? undefined : error => fail.call(controller, error));
              state = {control, supplied: false, pending: false};
              controllers.set(controller, state);
            }
            if (key === "cancel") state.control.settle();
            if (key === "abort") state.control.abortSink(values[0]);
            if (writable) state.pending = true;
            const result = callback === undefined ? undefined : Reflect.apply(callback, source, values);
            // Do not probe a thenable or change the promise returned to
            // the provider. A later operation or closed observes settlement.
            if (writable) state.pending = object(result);
            return result;
          };
        }});
      }
      args[0] = dictionary;
      const result = Reflect.construct(target, args, newTarget);
      // An error raised by a synchronous start() waits for the provider's
      // start reaction, which is already queued once construction returns.
      const current = state!;
      const failure = current.failed;
      if (failure && !current.pending) queueMicrotask(() => current.control.settle(failure.reason));
      return current.control.bind(result);
    },
  });
  // Keep global, stream/web, and instance constructor identities aligned.
  Object.defineProperty(provider.prototype, "constructor", {value: ctor});
  return ctor;
}

export const ReadableStream = expose(streams.ReadableStream, false);
export const WritableStream = expose(streams.WritableStream, true);
