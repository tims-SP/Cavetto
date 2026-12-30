// Spec: docs/specs/node-compat.md
import {ReadableStream, type QueuingStrategy, type ReadableByteStreamController, type ReadableStreamDefaultController} from "web-streams-polyfill";
import {Readable, type Writable} from "node:stream";
import {Buffer} from "node:buffer";
import {received} from "./argument-errors.ts";
import {inspect} from "node:util";

// Reuse the same cancellation path as pipeline(). It preserves a caller's
// reason and supplies AbortError only for an unfinished stream without one.
export const {destroyer}: {
  destroyer(stream: Readable | Writable, reason: unknown): void;
} = require("readable-stream/lib/internal/streams/destroy.js");

// Node keeps one passive listener after readable completion. destroy() can set
// destroyed before it dispatches an error, including while the reader cancels.
function ignoreLateError() {}

export function abortError(cause?: Error) {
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
  throw Object.assign(new TypeError('The "' + key + '" argument must be ' + expected + '. Received ' + received(value)),
    {code: "ERR_INVALID_ARG_TYPE"});
}

function invalidType(value: unknown): TypeError {
  const error = new TypeError(
    `The property 'options.type' must be one of: 'bytes', undefined. Received ${inspect(value)}`,
  );
  (error as Error & {code: string}).code = "ERR_INVALID_ARG_VALUE";
  return error;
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
  if (type !== undefined && type !== "bytes") throw invalidType(type);
  const isBytes = type === "bytes";
  let ctrl!: ReadableByteStreamController | ReadableStreamDefaultController<unknown>;
  let canceled = false;
  let closed = false;

  const detach = () => {
    if (!stream.listeners("error").includes(ignoreLateError)) stream.on("error", ignoreLateError);
    stream.off("data", onData);
    stream.off("end", onEnd);
    stream.off("error", onError);
    stream.off("close", onClose);
  };

  const onData = (chunk: unknown) => {
    if (canceled || closed) return;
    if ("byobRequest" in ctrl) {
      const bytes = toBytes(chunk);
      if (bytes.byteLength) ctrl.enqueue(bytes);
    } else {
      ctrl.enqueue(!stream.readableObjectMode && Buffer.isBuffer(chunk) ? new Uint8Array(chunk) : chunk);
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
      }
    } else {
      ctrl.close();
    }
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
    ctrl.error(webStreamError(error));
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
    detach();
    stream.pause();
    destroyer(stream, reason);
  };

  const highWaterMark = stream.readableHighWaterMark;
  if (isBytes) {
    return new ReadableStream({type: "bytes", start: attach, pull, cancel}, {highWaterMark});
  }
  const strategy = options?.strategy ?? (stream.readableObjectMode
    ? {highWaterMark} : {highWaterMark, size: (chunk: unknown) => (chunk as ArrayBufferView).byteLength});
  if (typeof strategy !== "object" || Array.isArray(strategy)) invalidStreamArgument("strategy", strategy);
  return new ReadableStream<unknown>({start: attach, pull, cancel}, strategy);
}
