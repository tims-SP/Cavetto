// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {Duplex, Readable, Writable} from "node:stream";
import type {DuplexOptions, ReadableOptions, WritableOptions} from "node:stream";
import {inspect} from "node:util";
import {ReadableStream, WritableStream} from "web-streams-polyfill";
import {invalidStreamArgument} from "./web-readable.ts";

type Complete = (error?: Error | null) => void;

// Observe only the locks already acquired by a successful fromWeb adapter.
// finished() must neither consume the stream nor obtain its own lock.
const completions = new WeakMap<object, Promise<void>>();
export function webCompletion(stream: object) { return completions.get(stream); }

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
  void Promise.all(work).then(() => done(error), () => done(error)).catch(cause => {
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
    observe(node: Readable, onFailure?: () => void) {
      const completion = reader.closed;
      completions.set(stream, completion);
      void completion.then(() => { closed = true; }, error => {
        closed = true;
        onFailure?.();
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
        const complete = () => {
          try {
            done(error);
          } catch (cause) {
            process.nextTick(() => { throw cause; });
          }
        };
        const cancellation = work[0];
        if (cancellation) void cancellation.then(complete, complete);
        else complete();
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

// Writes are acknowledged only after the Web sink settles them. A corked
// batch can be submitted together because the writer preserves chunk order.
function writePort(stream: WritableStream<unknown>) {
  const writer = stream.getWriter();
  let closed = false;
  function complete(node: Writable, work: Promise<void>, done: Complete) {
    void work.then(() => done(), error => done(asError(error))).catch(error => {
      process.nextTick(() => node.destroy(asError(error)));
    });
  }
  return {
    write(this: Writable, chunk: unknown, _encoding: BufferEncoding, done: Complete) {
      complete(this, writer.write(chunk), done);
    },
    writev(this: Writable, chunks: readonly {chunk: unknown}[], done: Complete) {
      const writes = chunks.map(({chunk}) => writer.write(chunk));
      const batch = Promise.allSettled(writes).then(results => {
        for (const result of results) {
          if (result.status === "rejected") throw asError(result.reason);
        }
      });
      complete(this, batch, done);
    },
    final(this: Writable, done: Complete) {
      if (closed) return done();
      complete(this, writer.close(), done);
    },
    observe(node: Writable, onFailure?: () => void) {
      const completion = writer.closed;
      completions.set(stream, completion);
      void completion.then(() => {
        closed = true;
        if (!node.writableEnded && !node.destroyed) {
          node.destroy(Object.assign(new Error("Premature close"), {code: "ERR_STREAM_PREMATURE_CLOSE"}));
        }
      }, error => {
        closed = true;
        onFailure?.();
        node.destroy(asError(error));
      });
    },
    shutdown(error: Error | null, work: Promise<void>[], abort: boolean) {
      if (!closed) work.push(abort ? writer.abort(error) : writer.close());
    },
    release() { writer.releaseLock(); },
  };
}

export function fromWritable(stream: WritableStream<unknown>, options: WritableOptions = {}): Writable {
  if (!(stream instanceof WritableStream)) invalidStreamArgument("writableStream", stream, "an instance of WritableStream");
  checkObject(options, "options");
  const {highWaterMark, decodeStrings = true, objectMode = false, signal} = options;
  checkMode(objectMode, "options.objectMode");
  checkMode(decodeStrings, "options.decodeStrings");

  const sink = writePort(stream);
  try {
    const node = new Writable({
      highWaterMark, decodeStrings, objectMode, signal,
      write: sink.write, writev: sink.writev, final: sink.final,
      destroy(error, done) {
        const work: Promise<void>[] = [];
        sink.shutdown(error, work, error !== null);
        finishDestroy(work, error, done);
      },
    });
    sink.observe(node);
    return node;
  } catch (error) {
    sink.release();
    throw error;
  }
}

type StreamPair = {readable: ReadableStream<unknown>; writable: WritableStream<unknown>};

export function fromDuplex(pair: StreamPair, options: DuplexOptions = {}): Duplex {
  checkObject(pair, "pair");
  const {readable, writable} = pair;
  if (!(readable instanceof ReadableStream)) invalidStreamArgument("pair.readable", readable, "an instance of ReadableStream");
  if (!(writable instanceof WritableStream)) invalidStreamArgument("pair.writable", writable, "an instance of WritableStream");
  checkObject(options, "options");
  const {allowHalfOpen = false, objectMode = false, encoding, decodeStrings = true, highWaterMark, signal} = options;
  checkMode(objectMode, "options.objectMode");
  checkEncoding(encoding);

  const sink = writePort(writable);
  const release = [sink.release];
  try {
    const source = readPort(readable);
    release.push(source.release);
    // Own both ports on the returned duplex so its queue limits, signal
    // and half-close policy apply to the actual reads and writes.
    let failed = false;
    const onFailure = () => { failed = true; };
    const node = new Duplex({
      allowHalfOpen, objectMode, encoding, decodeStrings, highWaterMark, signal,
      read: source.read,
      write: sink.write, writev: sink.writev, final: sink.final,
      destroy(error, done) {
        const work: Promise<void>[] = [];
        // A rejected closed promise already owns the failure. Do not
        // issue a second shutdown to the opposite port in that case.
        if (!failed) {
          sink.shutdown(error, work, true);
          source.cancel(error, work);
        }
        finishDestroy(work, error, done);
      },
    });
    sink.observe(node, onFailure);
    source.observe(node, onFailure);
    return node;
  } catch (error) {
    for (const unlock of release) unlock();
    throw error;
  }
}
