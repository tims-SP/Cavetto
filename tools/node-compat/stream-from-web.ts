// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {Readable} from "node:stream";
import type {ReadableOptions} from "node:stream";
import {inspect} from "node:util";
import {ReadableStream} from "web-streams-polyfill";
import {invalidStreamArgument} from "./web-readable.ts";

type Complete = (error?: Error | null) => void;

function asError(reason: unknown): Error {
  return reason instanceof Error ? reason : new Error(String(reason));
}

function checkObject(value: unknown, name: string): void {
  if (!value || typeof value !== "object" || Array.isArray(value)) invalidStreamArgument(name, value);
}

function checkMode(value: unknown, name: string): void {
  if (typeof value !== "boolean") invalidStreamArgument(name, value, "of type boolean");
}

function checkEncoding(encoding: unknown): void {
  if (encoding !== undefined && (typeof encoding !== "string" || !Buffer.isEncoding(encoding))) {
    throw Object.assign(new TypeError("The argument 'options.encoding' is invalid. Received " + inspect(encoding)),
      {code: "ERR_INVALID_ARG_VALUE"});
  }
}

// Never replace the reason supplied to destroy() with a cleanup failure.
// Complete outside a rejected Promise if a Node close listener itself throws.
function finishDestroy(work: Promise<void>[], error: Error | null, done: Complete): void {
  if (!work.length) return done(error);
  void Promise.allSettled(work).then(() => done(error)).catch(cause => {
    process.nextTick(() => { throw cause; });
  });
}

function readPort(stream: ReadableStream<unknown>) {
  const reader = stream.getReader();
  let closed = false;
  return {
    read(this: Readable) {
      // Node requests another chunk only after push() and only while the
      // read side needs more data. An in-flight read can be cancelled.
      void reader.read().then(({done, value}) => {
        if (!this.destroyed) this.push(done ? null : value);
      }).catch(error => { this.destroy(asError(error)); });
    },
    observe(node: Readable) {
      void reader.closed.then(() => { closed = true; }, error => {
        closed = true;
        node.destroy(asError(error));
      });
    },
    cancel(error: Error | null, work: Promise<void>[]) {
      if (!closed) work.push(reader.cancel(error));
    },
    release() { reader.releaseLock(); },
  };
}

export function fromReadable(stream: ReadableStream<unknown>, options: ReadableOptions = {}): Readable {
  if (!(stream instanceof ReadableStream)) invalidStreamArgument("readableStream", stream, "an instance of ReadableStream");
  checkObject(options, "options");
  const {highWaterMark, encoding, objectMode = false, signal} = options;
  checkEncoding(encoding);
  checkMode(objectMode, "options.objectMode");

  const source = readPort(stream);
  try {
    const node = new Readable({
      highWaterMark, encoding, objectMode, signal,
      read: source.read,
      destroy(error, done) {
        const work: Promise<void>[] = [];
        source.cancel(error, work);
        finishDestroy(work, error, done);
      },
    });
    source.observe(node);
    return node;
  } catch (error) {
    // A rejected constructor must not consume the caller's stream.
    source.release();
    throw error;
  }
}
