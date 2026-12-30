// Spec: docs/specs/node-compat.md
import {ReadableStream, WritableStream} from "web-streams-polyfill";
import {abortError, toReadable, invalidStreamArgument} from "./web-readable.ts";
import {EventEmitter} from "node:events";
import {Duplex, finished, Readable, Writable} from "node:stream";
import {types} from "node:util";
import type {ReadableOptions, WritableOptions} from "node:stream";

function asError(reason: unknown) {
  return reason instanceof Error ? reason : new Error(String(reason));
}

function fromReadable(stream: ReadableStream, options?: ReadableOptions) {
  // Readable.from preserves backpressure and cancels the async iterator on destroy.
  return Readable.from(stream, {objectMode: false, ...options});
}

type PendingWrite = {resolve(): void; reject(error: unknown): void};
// Legacy streams may emit another error after finished() has settled.
function ignoreLateError() {}

function toWritable(stream: Writable) {
  if (!stream || typeof stream.write !== "function" || typeof stream.on !== "function") {
    invalidStreamArgument("streamWritable", stream, "an stream.Writable");
  }
  if (stream.destroyed || !stream.writable || stream.writableEnded) {
    const closed = new WritableStream();
    void closed.close();
    return closed;
  }
  const objectMode = stream.writableObjectMode;
  const highWaterMark = stream.writableHighWaterMark;
  const strategy = objectMode ? {highWaterMark} : {
    highWaterMark,
    size(chunk: unknown) {
      const data = chunk as {byteLength?: number; length?: number} | null;
      return data?.byteLength ?? data?.length ?? 1;
    },
  };
  // A write is accepted as soon as Node buffers it. Only backpressure
  // blocks the next write. Closing still waits for the sink to finish.
  let drain: PendingWrite | undefined;
  let closing: PendingWrite | undefined;
  let settled = false;
  function onDrain() {
    drain?.resolve();
    drain = undefined;
  }
  return new WritableStream<unknown>({
    start(controller) {
      const cleanup = finished(stream, {readable: false}, error => {
        settled = true;
        cleanup();
        stream.off("drain", onDrain);
        if (!stream.listeners?.("error").includes(ignoreLateError)) stream.on("error", ignoreLateError);
        if (!error && closing) {
          closing.resolve();
        } else {
          const reason = error?.code === "ERR_STREAM_PREMATURE_CLOSE" ? abortError(error) : error ?? abortError();
          drain?.reject(reason);
          closing?.reject(reason);
          controller.error(reason);
        }
        drain = closing = undefined;
      });
      // Keep the registration order from toWeb(). A later drain listener
      // can fail the stream, but the accepted write has already drained.
      stream.on("drain", onDrain);
    },
    write(chunk) {
      const value = !objectMode && types.isAnyArrayBuffer(chunk) ? new Uint8Array(chunk) : chunk;
      if (stream.write(value) || !stream.writableNeedDrain) return;
      return new Promise<void>((resolve, reject) => {
        drain = {resolve, reject};
        // A legacy sink can emit error inside write(), removing our listener
        // before it returns false. That write still awaits its own drain.
        if (settled) stream.once("drain", onDrain);
      });
    },
    close() {
      if (stream.writableEnded) return;
      return new Promise<void>((resolve, reject) => {
        closing = {resolve, reject};
        stream.end();
      });
    },
    abort(reason) {
      stream.destroy(asError(reason));
    },
  }, strategy);
}

function fromWritable(stream: WritableStream, options?: WritableOptions) {
  const writer = stream.getWriter();
  return new Writable({
    ...options,
    write(chunk, _encoding, callback) {
      void writer.write(chunk).then(() => callback(), error => callback(asError(error)));
    },
    final(callback) {
      void writer.close().then(() => callback(), error => callback(asError(error)));
    },
    destroy(error, callback) {
      const complete = (reason: Error | null) => {
        writer.releaseLock();
        callback(reason);
      };
      void writer.abort(error).then(() => complete(error), reason => complete(asError(reason)));
    },
  });
}

// Node reserves common event keys when creating each stream. Keep numeric
// keys first and preserve insertion order for other strings and symbols.
function orderEventNames(stream: Readable | Writable, reserved: readonly string[]) {
  const names = EventEmitter.prototype.eventNames.call(stream);
  const indexKeys: string[] = [];
  const symbols: symbol[] = [];
  const other = new Set<string>();
  for (const name of names) {
    if (typeof name === "symbol") {
      symbols.push(name);
    } else if (isIndexKey(name)) {
      indexKeys.push(name);
    } else if (!reserved.includes(name)) {
      other.add(name);
    }
  }
  const result: (string | symbol)[] = [];
  for (const key of indexKeys) result.push(key);
  for (const name of reserved) {
    if (names.includes(name)) result.push(name);
  }
  for (const key of other) result.push(key);
  for (const symbol of symbols) result.push(symbol);
  return result;
}

function isIndexKey(key: string) {
  if (!/^(0|[1-9][0-9]*)$/.test(key)) return false;
  const value = Number(key);
  return value <= 4294967294 && String(value) === key;
}

const READABLE_EVENTS = ["close", "error", "data", "end", "readable"] as const;
const WRITABLE_EVENTS = ["close", "error", "prefinish", "finish", "drain"] as const;
const DUPLEX_EVENTS = ["close", "error", "prefinish", "finish", "drain", "data", "end", "readable"] as const;

export function installAdapters() {
  // The browser build of readable-stream leaves these static adapters unbound.
  Object.assign(Readable, {toWeb: toReadable, fromWeb: fromReadable});
  Object.assign(Writable, {toWeb: toWritable, fromWeb: fromWritable});
  Readable.prototype.eventNames = function(this: Readable) {
    return orderEventNames(this, READABLE_EVENTS);
  };
  Writable.prototype.eventNames = function(this: Writable) {
    return orderEventNames(this, WRITABLE_EVENTS);
  };
  Duplex.prototype.eventNames = function(this: Duplex) {
    return orderEventNames(this, DUPLEX_EVENTS);
  };
  Object.assign(Duplex, {
    toWeb(stream: Duplex, options?: {readableType?: "bytes"; type?: "bytes"}) {
      if (!(stream instanceof Duplex)) invalidStreamArgument("duplex", stream, "an stream.Duplex");
      if (options !== undefined && (!options || typeof options !== "object" || Array.isArray(options))) {
        invalidStreamArgument("options", options);
      }
      const type = options?.readableType ?? options?.type;
      if (stream.destroyed) {
        const readable = type === "bytes" ? new ReadableStream({type}) : new ReadableStream();
        void readable.cancel();
        return {readable, writable: toWritable(stream)};
      }
      return {readable: toReadable(stream, {type}), writable: toWritable(stream)};
    },
    fromWeb(pair: {readable: ReadableStream; writable: WritableStream}, options?: {objectMode?: boolean; highWaterMark?: number}) {
      // readable-stream also accepts Node pairs, missing from @types/node 22.
      const from = Duplex.from as typeof Duplex.from & ((pair: {readable: Readable; writable: Writable}) => Duplex);
      return from({
        readable: fromReadable(pair.readable, options),
        writable: fromWritable(pair.writable, options),
      });
    },
  });
}

// One side's write callback is released by the peer's read when its queue
// reaches highWaterMark. Closing the write half does not close the read half.
export function duplexPair(options: import("node:stream").DuplexOptions = {}) {
  type Complete = (error?: Error | null) => void;
  const blocked = new WeakMap<Duplex,Complete>();
  function side() {
    return new Duplex({
      ...options,
      read(this: Duplex) {
        const done = blocked.get(this);
        blocked.delete(this);
        done?.();
      },
      write(this: Duplex, chunk, _encoding, done) {
        const peer = this === left ? right : left;
        if (peer.destroyed) {
          done(Object.assign(new Error("Peer stream destroyed"), {code:"ERR_STREAM_DESTROYED"}));
        } else if (peer.push(chunk)) {
          done();
        } else {
          blocked.set(peer,done);
        }
      },
      final(this: Duplex, done) {
        (this === left ? right : left).push(null);
        done();
      },
      destroy(this: Duplex, error, done) {
        const pending = blocked.get(this);
        blocked.delete(this);
        pending?.(error ?? Object.assign(new Error("Peer stream destroyed"),{code:"ERR_STREAM_DESTROYED"}));
        done(error);
      },
    });
  }
  const left: Duplex = side();
  const right: Duplex = side();
  return [left,right] as const;
}
