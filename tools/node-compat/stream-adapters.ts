// Spec: docs/specs/node-compat.md
import {ReadableStream, WritableStream} from "web-streams-polyfill";
import {
  abortError, destroyer, invalidStreamArgument, invalidStreamProperty, toReadable, webStreamError,
} from "./web-readable.ts";
import {EventEmitter} from "node:events";
import {Duplex, finished, Readable, Writable} from "node:stream";
import {types} from "node:util";
import {fromDuplex, fromReadable, fromWritable} from "./stream-from-web.ts";
import {WebControl} from "./web-stream-control.ts";

type PendingWrite = {resolve(): void; reject(error: unknown): void};
// Legacy streams may emit another error after finished() has settled.
function ignoreLateError() {}

function toWritable(stream: Writable) {
  if (!stream || typeof stream.write !== "function" || typeof stream.on !== "function") {
    invalidStreamArgument("streamWritable", stream, "an stream.Writable");
  }
  if (stream.destroyed || !stream.writable || stream.writableEnded) {
    const closed = new WritableStream();
    const lifetime = new WebControl();
    void closed.close().then(() => lifetime.settle());
    return lifetime.bind(closed);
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
  let failure: unknown;
  function onDrain() {
    drain?.resolve();
    drain = undefined;
  }
  let lifetime!: WebControl;
  const result = new WritableStream<unknown>({
    start(controller) {
      let cleanup = () => {};
      const end = (error?: Error | null) => {
        if (settled) return;
        settled = true;
        cleanup();
        stream.off("drain", onDrain);
        if (!stream.listeners?.("error").includes(ignoreLateError)) stream.on("error", ignoreLateError);
        if (!error && closing) {
          closing.resolve();
        } else {
          const reason = error == null ? abortError() : webStreamError(error);
          failure = reason;
          drain?.reject(reason);
          closing?.reject(reason);
          controller.error(reason);
          // No caller needs to hold a writer for the sink to fail. Pending
          // writes and closes still settle through their observed promises.
          if (!drain && !closing && !lifetime.sinkAborted) lifetime.settle(reason);
        }
        drain = closing = undefined;
      };
      lifetime = new WebControl(end);
      cleanup = finished(stream, {readable: false}, end);
      // Keep the registration order from toWeb(). A later drain listener
      // can fail the stream, but the accepted write has already drained.
      if (settled) cleanup();
      else stream.on("drain", onDrain);
    },
    write(chunk) {
      const value = !objectMode && types.isAnyArrayBuffer(chunk) ? new Uint8Array(chunk) : chunk;
      function waitForDrain() {
        return new Promise<void>((resolve, reject) => {
          drain = {resolve, reject};
        });
      }
      function submit() {
        if (settled || stream.destroyed || stream.writableEnded || !stream.writable) {
          throw failure ?? stream.errored ?? abortError();
        }
        const accepted = stream.write(value);
        if (settled) throw failure ?? abortError();
        if (!accepted && stream.writableNeedDrain) return waitForDrain();
      }
      if (settled) throw failure ?? abortError();
      if (stream.writableNeedDrain) return waitForDrain().then(submit);
      return submit();
    },
    close() {
      if (stream.writableEnded) return;
      return new Promise<void>((resolve, reject) => {
        closing = {resolve, reject};
        stream.end();
      });
    },
    abort(reason) {
      lifetime.abortSink(reason);
      destroyer(stream, reason);
    },
  }, strategy);
  return lifetime.bind(result);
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
      if (stream.destroyed || !stream.readable) {
        // An inactive half has no Node source to observe. Keep a byte
        // reader available for BYOB without attaching any source listeners.
        if (type !== undefined && `${type}` !== "bytes") invalidStreamProperty("source.type", type);
        const readable = type === undefined ? new ReadableStream() : new ReadableStream({type: "bytes"});
        const lifetime = new WebControl();
        void readable.cancel();
        lifetime.settle();
        return {readable: lifetime.bind(readable), writable: toWritable(stream)};
      }
      return {readable: toReadable(stream, {type}), writable: toWritable(stream)};
    },
    fromWeb: fromDuplex,
  });
}

// Each side serializes writes. Its peer can owe one read acknowledgement
// or one EOF acknowledgement, never both.
export function duplexPair(options: import("node:stream").DuplexOptions = {}) {
  type Complete = (error?: Error | null) => void;
  const peers = new WeakMap<Duplex, Duplex>();
  const pending = new WeakMap<Duplex, {done: Complete; end?: () => void}>();
  const destroyed = () => Object.assign(new Error("Peer stream destroyed"), {code: "ERR_STREAM_DESTROYED"});

  function take(reader: Duplex) {
    const wait = pending.get(reader);
    if (!wait) return;
    pending.delete(reader);
    if (wait.end) reader.off("end", wait.end);
    return wait.done;
  }

  function side() {
    return new Duplex({
      ...options,
      read(this: Duplex) {
        if (!pending.get(this)?.end) take(this)?.();
      },
      write(this: Duplex, chunk, _encoding, done) {
        const peer = peers.get(this)!;
        if (peer.destroyed) return done(destroyed());
        if (chunk.length === 0) return process.nextTick(done);
        // push can invoke a data listener which immediately destroys a side.
        pending.set(peer, {done});
        peer.push(chunk);
      },
      final(this: Duplex, done) {
        const peer = peers.get(this)!;
        if (peer.readableEnded || peer.destroyed) return done();
        const end = () => take(peer)?.();
        pending.set(peer, {done, end});
        peer.once("end", end);
        peer.push(null);
      },
      destroy(this: Duplex, error, done) {
        const peer = peers.get(this);
        if (peer) {
          // A destroyed reader cannot acknowledge a write or emit end.
          // Detach first, then settle callbacks once outside the destroy stack.
          const incoming = take(this);
          const outgoing = take(peer);
          process.nextTick(() => {
            if (!peer.destroyed) {
              if (error) peer.destroy();
              else peer.push(null);
            }
            outgoing?.(error ?? destroyed());
            incoming?.(error ? destroyed() : undefined);
          });
        }
        done(error);
      },
    });
  }
  const left = side();
  const right = side();
  peers.set(left, right);
  peers.set(right, left);
  return [left, right] as const;
}
