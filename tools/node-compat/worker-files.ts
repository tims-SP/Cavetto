// Spec: docs/specs/node-compat.md
import { EventEmitter } from "node:events";
import { Buffer } from "node:buffer";
import { Readable } from "node:stream";
import { writeArgs } from "./fs-write-args.cjs";
import { fileChunk, type FileOperation, type FileReply, type FileRequest, type FileTicket } from "./thread-file-protocol.ts";
let transmit: (request:FileRequest)=>void;
export function setupFiles(send:typeof transmit) { transmit=send; }

type FileEncoding = BufferEncoding | "buffer";
type PendingEntry = { resolve: (reply: FileReply) => void; reject: (error: Error) => void };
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
  entry.resolve(reply);
}

export function filesBusy(): boolean {
  return pending.size > 0;
}

function send(ticket: FileTicket, operation: FileOperation): Promise<FileReply> {
  return new Promise((resolve, reject) => {
    const request = nextRequestId++;
    pending.set(request, { resolve, reject });
    try {
      transmit({kind: "file", id: ticket.id, request, ...operation});
    } catch (error) {
      pending.delete(request);
      reject(error instanceof Error ? error : makeError(String(error)));
    }
  });
}

async function writeChunk(ticket: FileTicket, bytes: Buffer, position: number | null) {
  const chunk = bytes.subarray(0, fileChunk);
  const {bytesWritten} = await send(ticket, {op:"write", data:chunk.toString("base64"), position});
  if (bytesWritten === undefined || !Number.isSafeInteger(bytesWritten) || bytesWritten < 0 ||
      bytesWritten > chunk.length) throw makeError("EIO");
  return bytesWritten;
}

type Lease = {ticket:FileTicket; busy:number; streams:number; finishClose?:()=>void};
const leases = new WeakMap<object,Lease>();
export function returnId(handle:object) {
  const lease=leases.get(handle);
  return lease?.busy===0 && lease.streams===0 ? lease.ticket.id : undefined;
}
export function detach(handle:object) {leases.delete(handle);}

const transferred = Symbol("transferred FileHandle");
class FileHandle extends EventEmitter {
  get fd() {return leases.get(this)?.ticket.fd ?? -1;}
  #closePromise: Promise<void> | null = null;

  constructor(token: typeof transferred, ticket: FileTicket) {
    super();
    if (token !== transferred) throw makeError("ERR_ILLEGAL_CONSTRUCTOR");
    leases.set(this,{ticket,busy:0,streams:0});
  }

  // Reserve before evaluating any options getters. A call to close detaches
  // immediately, but its final frame must follow all outstanding operations.
  async #run<T>(operation:(ticket:FileTicket)=>Promise<T>):Promise<T> {
    const lease=leases.get(this);
    if (!lease) throw makeError("EBADF", "EBADF: file descriptor is closed");
    lease.busy++;
    try { return await operation(lease.ticket); }
    finally { if (--lease.busy === 0) lease.finishClose?.(); }
  }

  write<T extends string | NodeJS.ArrayBufferView>(data:T, offset?:unknown, length?:unknown, position?:unknown) {
    return this.#run(async ticket => {
      const args = writeArgs(data,offset,length,position);
      const bytesWritten = await writeChunk(ticket,args.bytes,args.position);
      return {bytesWritten,buffer:data};
    });
  }
  sync() { return this.#run(async ticket => { await send(ticket,{op:"sync"}); }); }
  datasync() { return this.#run(async ticket => { await send(ticket,{op:"datasync"}); }); }

  async read(
    buffer: NodeJS.ArrayBufferView = Buffer.alloc(16384),
    offset = 0,
    length = buffer.byteLength - offset,
    position: number | null = null,
  ): Promise<{ bytesRead: number; buffer: NodeJS.ArrayBufferView }> {
    if (!ArrayBuffer.isView(buffer)) throw makeError("ERR_INVALID_ARG_TYPE");
    if (!Number.isSafeInteger(offset) || !Number.isSafeInteger(length) ||
        offset < 0 || length < 0 || offset + length > buffer.byteLength) {
      throw makeError("ERR_OUT_OF_RANGE", "ERR_OUT_OF_RANGE: read out of bounds");
    }
    if (position!==null && position!==-1 && (!Number.isSafeInteger(position) || position<0)) {
      throw makeError("ERR_OUT_OF_RANGE");
    }
    return this.#run(async ticket => {
      if (length === 0) return {bytesRead:0,buffer};
      const reply = await send(ticket,{op:"read",length:Math.min(length,fileChunk),position:position===-1?null:position});
      const chunk = Buffer.from(reply.data ?? "", "base64");
      const bytesRead = Math.min(chunk.length, length);
      new Uint8Array(buffer.buffer,buffer.byteOffset+offset,bytesRead).set(chunk.subarray(0,bytesRead));
      return { bytesRead, buffer };
    });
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
    this.#closePromise = new Promise<void>((resolve,reject) => {
      const finish = () => send(lease.ticket,{op:"close"}).then(() => resolve(),reject);
      if (lease.busy) lease.finishClose = finish;
      else finish();
    });
    this.emit("close");
    return this.#closePromise;
  }
}

export function discardFile(ticket: FileTicket): void {
  void send(ticket,{op:"close"}).catch(() => undefined);
}

export function adoptFile(ticket: FileTicket): FileHandle {
  return new FileHandle(transferred,ticket);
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
        lease.streams--;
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
  lease.streams++;
  return stream;
}
