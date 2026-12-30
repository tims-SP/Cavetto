// Spec: docs/specs/node-compat.md
import { EventEmitter } from "node:events";
import { Buffer } from "node:buffer";
import { Readable } from "node:stream";
import { MAX, fail, gatherBytes, toBytes, writeArgs } from "./fs-write-args.cjs";
import { fileChunk, fileInflight, type FileOperation, type FileReply, type FileRequest, type FileTicket } from "./thread-file-protocol.ts";
let transmit: (request:FileRequest)=>void;
export function setupFiles(send:typeof transmit) { transmit=send; }

type FileEncoding = BufferEncoding | "buffer";
type FileOptions = BufferEncoding | { encoding?: BufferEncoding | null; signal?: AbortSignal; flush?: boolean };
type FileChunk = string | NodeJS.ArrayBufferView;
type FileData = FileChunk | Iterable<FileChunk> | AsyncIterable<FileChunk>;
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
let activeOperations = 0;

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

function checkAborted(signal?:AbortSignal) {
  if (signal?.aborted) throw Object.assign(makeError("ABORT_ERR","The operation was aborted"),
    {name:"AbortError",cause:signal.reason});
}

function fileOptions(options: FileOptions) {
  const encoding = typeof options === "string" ? options : options?.encoding;
  const signal = typeof options === "string" ? undefined : options?.signal;
  if (encoding != null && !Buffer.isEncoding(encoding)) {
    throw fail(`Unknown encoding: ${encoding}`,"ERR_INVALID_ARG_VALUE");
  }
  if (signal !== undefined && typeof signal?.aborted !== "boolean") throw fail("Invalid AbortSignal");
  return {encoding,signal};
}

async function readChunk(ticket:FileTicket, length:number, position:number|null) {
  const reply = await send(ticket,{op:"read",length:Math.min(length,fileChunk),position});
  return Buffer.from(reply.data ?? "", "base64");
}

async function writeChunk(ticket: FileTicket, bytes: Buffer, position: number | null) {
  const chunk = bytes.subarray(0, fileChunk);
  const length = chunk.length;
  const {bytesWritten} = await send(ticket, {op:"write", data:chunk.toString("base64"), position});
  if (bytesWritten === undefined || !Number.isSafeInteger(bytesWritten) || bytesWritten < 0 ||
      bytesWritten > length) throw makeError("EIO");
  return bytesWritten;
}

async function writeAll(ticket:FileTicket, bytes:Buffer, position:number|null, signal?:AbortSignal) {
  let written = 0;
  do {
    checkAborted(signal);
    const count = await writeChunk(ticket,bytes.subarray(written),position === null ? null : position + written);
    checkAborted(signal);
    if (count === 0 && written < bytes.length) throw makeError("EIO","File write made no progress");
    written += count;
  } while (written < bytes.length);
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
    // Reserve before snapshotting a potentially large multi-frame input.
    if (activeOperations >= fileInflight) throw makeError("EAGAIN");
    activeOperations++;
    lease.busy++;
    try { return await operation(lease.ticket); }
    finally {
      activeOperations--;
      if (--lease.busy === 0) lease.finishClose?.();
    }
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
      const chunk = await readChunk(ticket,length,position===-1?null:position);
      const bytesRead = Math.min(chunk.length, length);
      new Uint8Array(buffer.buffer,buffer.byteOffset+offset,bytesRead).set(chunk.subarray(0,bytesRead));
      return { bytesRead, buffer };
    });
  }

  readFile(options:FileOptions = {}): Promise<Buffer | string> {
    return this.#run(async ticket => {
      const {encoding,signal} = fileOptions(options);
      const chunks: Buffer[] = [];
      let total = 0;
      for (;;) {
        checkAborted(signal);
        const chunk = await readChunk(ticket,fileChunk,null);
        checkAborted(signal);
        if (!chunk.length) break;
        total += chunk.length;
        if (total > MAX) throw makeError("EFBIG", "EFBIG: file too large");
        chunks.push(chunk);
      }
      const data = Buffer.concat(chunks, total);
      return encoding != null ? data.toString(encoding) : data;
    });
  }

  writeFile(data:FileData, options:FileOptions = {}) {
    return this.#run(async ticket => {
      const config = fileOptions(options);
      const flush = typeof options === "string" ? undefined : options?.flush;
      if (flush != null && typeof flush !== "boolean") throw fail("Invalid options.flush");
      checkAborted(config.signal);
      // Validate the whole byte budget before the first write. Keep a fixed
      // snapshot while later frames wait for earlier acknowledgements.
      const view = ArrayBuffer.isView(data);
      const bytes = view || typeof data === "string" ? toBytes(data,config)
        : await gatherBytes(data,config,checkAborted);
      if (bytes.length > MAX) throw makeError("EFBIG","EFBIG: file too large");
      await writeAll(ticket,view ? Buffer.from(bytes) : bytes,null,config.signal);
    });
  }

  // Descriptor mode, append flag and cursor remain those of the original open.
  appendFile(data:FileData, options:FileOptions = {}) { return this.writeFile(data,options); }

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
