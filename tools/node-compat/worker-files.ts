// Spec: docs/specs/node-compat.md
import { EventEmitter } from "node:events";
import { Buffer } from "node:buffer";
import { Readable } from "node:stream";
import type {FileRequest} from "./thread-file-protocol.ts";
let transmit: (request:FileRequest)=>void;
export function setupFiles(send:typeof transmit) { transmit=send; }
import { fileChunk, type FileReply, type FileTicket } from "./thread-file-protocol.ts";

type FileEncoding = BufferEncoding | "buffer";
type PendingEntry = { resolve: (data: Buffer) => void; reject: (error: Error) => void };
type CreateReadStreamOptions = {
  encoding?: FileEncoding;
  fd?: FileHandle | null;
  autoClose?: boolean;
  signal?: AbortSignal;
  start?: number;
  end?: number;
  highWaterMark?: number;
};

const pending = new Map<number, PendingEntry>();
let nextRequestId = 1;

function makeError(code: string, message?: string): Error {
  const error = new Error(message ?? code) as Error & { code?: string };
  error.code = code;
  return error;
}

export function receiveFile(reply: FileReply): void {
  const entry = pending.get(reply.request);
  if (entry === undefined) return;
  pending.delete(reply.request);
  if (reply.error !== undefined) {
    entry.reject(makeError(reply.error));
    return;
  }
  entry.resolve(Buffer.from(reply.data ?? "", "base64"));
}

export function filesBusy(): boolean {
  return pending.size > 0;
}

function send(
  ticket: FileTicket,
  op: "read" | "close",
  length: number,
  position: number | null,
): Promise<Buffer> {
  return new Promise<Buffer>((resolve, reject) => {
    const request = nextRequestId++;
    pending.set(request, { resolve, reject });
    try {
      const payload:FileRequest =
        op === "read"
          ? { kind: "file", id: ticket.id, request, op, length, position }
          : { kind: "file", id: ticket.id, request, op };
      transmit(payload);
    } catch (error) {
      pending.delete(request);
      reject(error instanceof Error ? error : makeError(String(error)));
    }
  });
}

const leases = new WeakMap<object,{ticket:FileTicket;busy:number}>();
export function returnId(handle:object) {
  const lease=leases.get(handle);
  return lease?.busy===0 ? lease.ticket.id : undefined;
}
export function detach(handle:object) {leases.delete(handle);}

class FileHandle extends EventEmitter {
  get fd() {return leases.get(this)?.ticket.fd ?? -1;}
  #closePromise: Promise<void> | null = null;

  constructor(ticket: FileTicket) {
    super();
    leases.set(this,{ticket,busy:0});
  }

  async read(
    buffer: NodeJS.ArrayBufferView = Buffer.alloc(16384),
    offset = 0,
    length = buffer.byteLength - offset,
    position: number | null = null,
  ): Promise<{ bytesRead: number; buffer: NodeJS.ArrayBufferView }> {
    const lease=leases.get(this);
    if (!lease) throw makeError("EBADF", "EBADF: file descriptor is closed");
    if (!ArrayBuffer.isView(buffer)) throw makeError("ERR_INVALID_ARG_TYPE");
    if (!Number.isSafeInteger(offset) || !Number.isSafeInteger(length) ||
        offset < 0 || length < 0 || offset + length > buffer.byteLength) {
      throw makeError("ERR_OUT_OF_RANGE", "ERR_OUT_OF_RANGE: read out of bounds");
    }
    if (length === 0) return { bytesRead: 0, buffer };
    if (position!==null && position!==-1 && (!Number.isSafeInteger(position) || position<0)) {
      throw makeError("ERR_OUT_OF_RANGE");
    }
    lease.busy++;
    try {
      const chunk = await send(lease.ticket, "read", Math.min(length, fileChunk), position===-1?null:position);
      const bytesRead = Math.min(chunk.length, length);
      new Uint8Array(buffer.buffer,buffer.byteOffset+offset,bytesRead).set(chunk.subarray(0,bytesRead));
      return { bytesRead, buffer };
    } finally {lease.busy--;}
  }

  async readFile(
    options: BufferEncoding | { encoding?: BufferEncoding | null; signal?: AbortSignal } = {},
  ): Promise<Buffer | string> {
    const encoding = typeof options === "string" ? options : options.encoding;
    const signal = typeof options === "string" ? undefined : options.signal;
    if (encoding != null && !Buffer.isEncoding(encoding)) {
      throw Object.assign(new TypeError(`Unknown encoding: ${encoding}`),{code:"ERR_INVALID_ARG_VALUE"});
    }
    const checkAborted = () => {
      if (signal?.aborted) {
        const error = new Error("The operation was aborted") as Error & { code?: string; cause?: unknown };
        error.name = "AbortError";
        error.code = "ABORT_ERR";
        error.cause = signal.reason;
        throw error;
      }
    };
    const limit = 8 * 1024 * 1024;
    const chunks: Buffer[] = [];
    let total = 0;
    for (;;) {
      checkAborted();
      const buffer=Buffer.allocUnsafe(fileChunk);
      const {bytesRead}=await this.read(buffer,0,fileChunk,null);
      checkAborted();
      if (bytesRead === 0) break;
      total += bytesRead;
      if (total > limit) throw makeError("EFBIG", "EFBIG: file too large");
      chunks.push(buffer.subarray(0, bytesRead));
    }
    const data = Buffer.concat(chunks, total);
    return encoding != null ? data.toString(encoding) : data;
  }
  createReadStream(options:CreateReadStreamOptions={}) {
    return createReadStream(null,{...options,fd:this});
  }
  [Symbol.asyncDispose]() { return this.close(); }
  close(): Promise<void> {
    if (this.#closePromise !== null) return this.#closePromise;
    const lease=leases.get(this);
    if (!lease) return Promise.resolve();
    detach(this);
    this.#closePromise = send(lease.ticket, "close", 0, null).then(() => undefined);
    this.emit("close");
    return this.#closePromise;
  }
}

export function discardFile(ticket: FileTicket): void {
  void send(ticket, "close", 0, null).catch(() => undefined);
}

export function adoptFile(ticket: FileTicket): FileHandle {
  return new FileHandle(ticket);
}

export function createReadStream(_path: unknown, options: CreateReadStreamOptions={}): Readable {
  const handle = options.fd;
  if (!(handle instanceof FileHandle) || handle.fd === -1) {
    throw makeError("EACCES", "EACCES: invalid file descriptor");
  }
  const encoding = options.encoding;
  const start = options.start;
  const end = options.end ?? Infinity;
  let position = start ?? 0;
  if(!Number.isSafeInteger(position) || position<0 || end<position ||
     (end!==Infinity && !Number.isSafeInteger(end))) throw makeError("ERR_OUT_OF_RANGE");
  const lease=leases.get(handle);
  if (!lease) throw makeError("EBADF");
  let inFlight: Promise<void> | undefined;
  const stream = new Readable({
    signal: options.signal,
    highWaterMark: options.highWaterMark ?? fileChunk,
    encoding: encoding === undefined || encoding === "buffer" ? undefined : encoding,
    autoDestroy: true,
    read(size: number) {
      const remaining = end - position + 1;
      if (remaining <= 0) {
        this.push(null);
        return;
      }
      const length = Math.min(size, remaining, fileChunk);
      const buffer = Buffer.allocUnsafe(length);
      inFlight = handle.read(buffer, 0, length, start===undefined ? null : position).then(
        (result) => {
          if (this.destroyed) return;
          if (result.bytesRead === 0) {
            this.push(null);
            return;
          }
          position += result.bytesRead;
          this.push(buffer.subarray(0, result.bytesRead));
        },
        (error: unknown) => {
          this.destroy(error instanceof Error ? error : makeError(String(error)));
        },
      );
    },
    destroy(error: Error | null, callback: (error: Error | null) => void) {
      const finish = () => {
        lease.busy--;
        if (options.autoClose === false) {
          callback(error);
          return;
        }
        handle.close().then(
          () => callback(error),
          (e:Error) => callback(error ?? e),
        );
      };
      void Promise.resolve(inFlight).then(finish, finish);
    },
  });
  lease.busy++;
  return stream;
}
