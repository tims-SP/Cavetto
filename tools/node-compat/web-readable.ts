// Spec: docs/specs/node-compat.md
import {ReadableStream, type QueuingStrategy, type ReadableByteStreamController, type ReadableStreamDefaultController} from "web-streams-polyfill";
import {Readable, type Writable} from "node:stream";
import {Buffer} from "node:buffer";
import {received} from "./argument-errors.ts";
import {inspect} from "node:util";
import {WebControl} from "./web-stream-control.ts";

// Reuse the same cancellation path as pipeline(). It preserves a caller's
// reason and supplies AbortError only for an unfinished stream without one.
export const {destroyer}: {
  destroyer(stream: Readable | Writable, reason: unknown): void;
} = require("readable-stream/lib/internal/streams/destroy.js");

// Node keeps one passive listener after readable completion. destroy() can set
// destroyed before it dispatches an error, including while the reader cancels.
function ignoreLateError() {}

export function abortError(cause?: unknown) {
  return Object.assign(new Error("The operation was aborted", {cause}), {name:"AbortError", code:"ABORT_ERR"});
}

const zlibCodes: Record<string, number> = require("./linux-constants.json").zlib;
const zlibFailures = new Set(Object.keys(zlibCodes).filter(code => code === "Z_NEED_DICT" || zlibCodes[code]! < 0));

// Both toWeb adapters report premature termination as an abort and codec
// failures as Web type errors. Other errors retain their original identity.
export function webStreamError(cause: NodeJS.ErrnoException) {
  const code = cause?.code;
  if (code === "ERR_STREAM_PREMATURE_CLOSE") return abortError(cause);
  if (typeof code === "string" && (zlibFailures.has(code) || code.startsWith("ERR__ERROR_"))) {
    return Object.assign(new TypeError(undefined, {cause}), {code});
  }
  return cause;
}

export function invalidStreamArgument(key: string, value: unknown, expected = "of type object"): never {
  const kind = key.includes(".") ? "property" : "argument";
  throw Object.assign(new TypeError(`The "${key}" ${kind} must be ${expected}. Received ${received(value)}`),
    {code: "ERR_INVALID_ARG_TYPE"});
}

export function invalidStreamProperty(key: string, value: unknown, reason = "is invalid", Kind = TypeError): never {
  const text = inspect(value);
  const preview = text.length > 128 ? text.slice(0, 128) + "..." : text;
  throw Object.assign(new Kind(`The property '${key}' ${reason}. Received ${preview}`), {code: "ERR_INVALID_ARG_VALUE"});
}

function normalizeStrategy(strategy: QueuingStrategy<unknown>) {
  if (typeof strategy !== "object" && typeof strategy !== "function") invalidStreamArgument("strategy", strategy);
  // Node reads both properties before validating either. Pass only captured
  // values to the Web constructor so user accessors cannot run twice.
  const {size, highWaterMark} = strategy;
  const mark = highWaterMark === undefined ? 1 : +highWaterMark;
  if (Number.isNaN(mark) || mark < 0) invalidStreamProperty("strategy.highWaterMark", highWaterMark, "is invalid", RangeError);
  if (size !== undefined && typeof size !== "function") invalidStreamArgument("strategy.size", size, "of type function");
  return size === undefined ? {highWaterMark: mark} : {size, highWaterMark: mark};
}

function toBytes(chunk: unknown): Uint8Array {
  if (chunk instanceof Uint8Array) return new Uint8Array(chunk);
  if (ArrayBuffer.isView(chunk)) return new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength).slice();
  if (chunk instanceof ArrayBuffer) return new Uint8Array(chunk.slice(0));
  return new TextEncoder().encode(String(chunk));
}

export function toReadable(
  stream: Readable,
  options?: {strategy?: QueuingStrategy<unknown>; type?: "bytes" | undefined},
) {
  if (!(stream instanceof Readable)) invalidStreamArgument("streamReadable", stream, "an stream.Readable");
  if (options !== undefined && (!options || typeof options !== "object" || Array.isArray(options))) {
    invalidStreamArgument("options", options);
  }
  const type = options?.type;
  if (type !== undefined && type !== "bytes") invalidStreamProperty("options.type", type, "must be one of: 'bytes', undefined");
  const isBytes = type === "bytes";
  const readable = stream.readable;
  const objectMode = stream.readableObjectMode;
  let ctrl!: ReadableByteStreamController | ReadableStreamDefaultController<unknown>;
  let canceled = false;
  let closed = false;
  let supplied = false;
  const lifetime = new WebControl(isBytes ? undefined : error => {
    if (!closed && !canceled) {
      canceled = true;
      detach();
      stream.pause();
    }
    fail(error);
  });

  function fail(reason: unknown) {
    const open = ctrl.desiredSize !== null;
    ctrl.error(reason);
    if (open && ctrl.desiredSize === null) lifetime.settle(reason);
    else lifetime.complete();
  }

  const detach = () => {
    if (!stream.listeners("error").includes(ignoreLateError)) stream.on("error", ignoreLateError);
    stream.off("data", onData);
    stream.off("end", onEnd);
    stream.off("error", onError);
    stream.off("close", onClose);
  };

  const onData = (chunk: unknown) => {
    if (canceled || closed) return;
    supplied = true;
    if ("byobRequest" in ctrl) {
      const bytes = toBytes(chunk);
      if (bytes.byteLength) ctrl.enqueue(bytes);
    } else {
      ctrl.enqueue(!objectMode && Buffer.isBuffer(chunk) ? new Uint8Array(chunk) : chunk);
    }
    if (ctrl.desiredSize !== null && ctrl.desiredSize <= 0) stream.pause();
  };

  const finish = () => {
    if (canceled || closed) return;
    closed = true;
    detach();
    if (isBytes) {
      const req = (ctrl as ReadableByteStreamController).byobRequest;
      try {
        ctrl.close();
        req?.respond(0);
      } catch (error) {
        // EOF can split a multi-byte BYOB element. Keep the failure on
        // the Web reader, outside the Node stream's end event dispatch.
        ctrl.error(error);
        lifetime.complete();
        return;
      }
    } else {
      ctrl.close();
    }
    // A close request with buffered chunks is not yet a closed stream.
    if (!supplied) lifetime.settle();
  };

  const onEnd = finish;
  const onClose = () => {
    if (stream.readableEnded) return finish();
    const cause = Object.assign(new Error("Premature close"), {code:"ERR_STREAM_PREMATURE_CLOSE"});
    onError(stream.errored ?? cause);
  };
  const onError = (error: Error) => {
    if (canceled || closed) return;
    closed = true;
    detach();
    fail(webStreamError(error));
  };

  const attach = (controller: ReadableByteStreamController | ReadableStreamDefaultController<unknown>) => {
    ctrl = controller;
    if (stream.readableEnded || (!stream.readable && !stream.destroyed && !stream.errored)) return finish();
    if (stream.closed) return onClose();
    stream.pause();
    stream.on("data", onData);
    stream.once("end", onEnd);
    stream.once("close", onClose);
    stream.on("error", onError);
  };

  const pull = () => {
    if (!canceled && !closed) stream.resume();
  };

  const cancel = (reason: unknown) => {
    canceled = true;
    lifetime.settle();
    detach();
    stream.pause();
    destroyer(stream, reason);
  };

  if (!readable) {
    return lifetime.bind(isBytes ? new ReadableStream({type: "bytes", start: attach, cancel}) :
      new ReadableStream<unknown>({start: attach, cancel}));
  }
  const highWaterMark = stream.readableHighWaterMark;
  if (isBytes) {
    return lifetime.bind(new ReadableStream({type: "bytes", start: attach, pull, cancel}, {highWaterMark}));
  }
  const strategy = options?.strategy;
  const queue = strategy != null ? normalizeStrategy(strategy) : objectMode
    ? {highWaterMark} : {highWaterMark, size: (chunk: unknown) => (chunk as ArrayBufferView).byteLength};
  return lifetime.bind(new ReadableStream<unknown>({start: attach, pull, cancel}, queue));
}
