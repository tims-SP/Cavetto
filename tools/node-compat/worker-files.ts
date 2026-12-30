// Spec: docs/specs/node-compat.md
import { EventEmitter } from "node:events";
import { Buffer } from "node:buffer";
import { addAbortSignal, Readable, Writable } from "node:stream";
import { MAX, fail, gatherBytes, pos, readvBuf, scatter, toBytes, writeArgs } from "./fs-write-args.cjs";
import { fileChunk, fileInflight, type FileOperation, type FileReply, type FileRequest, type FileTicket } from "./thread-file-protocol.ts";
let transmit: (request:FileRequest)=>void;
export function setupFiles(send:typeof transmit) { transmit=send; }

type FileEncoding = BufferEncoding | "buffer";
type FileOptions = BufferEncoding | { encoding?: BufferEncoding | null; signal?: AbortSignal; flush?: boolean };
type FileChunk = string | NodeJS.ArrayBufferView;
type FileData = FileChunk | Iterable<FileChunk> | AsyncIterable<FileChunk>;
type PendingEntry = { resolve: (reply: FileReply) => void; reject: (error: Error) => void };
type CreateWriteStreamOptions = {
  encoding?: BufferEncoding;
  fd?: FileHandle | null;
  autoClose?: boolean;
  emitClose?: boolean;
  flush?: boolean;
  signal?: AbortSignal;
  start?: number;
  highWaterMark?: number;
  fs?: unknown;
};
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
const closing = Symbol("FileHandle closing");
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
  // Each vector operation maps to one authorized descriptor operation.
  // Validate the entire input before issuing it, then report the actual
  // short count. A retry could race another operation on the same cursor.
  writev<T extends readonly NodeJS.ArrayBufferView[]>(buffers:T, position?:number|null) {
    return this.#run(async ticket => {
      const {views,length}=readvBuf(buffers);
      if (!views.length) return {bytesWritten:0,buffers};
      const offset=pos(typeof position==="number" ? position : null);
      const bytes=Buffer.concat(views,Math.min(length,fileChunk));
      const bytesWritten=await writeChunk(ticket,bytes,offset);
      return {bytesWritten,buffers};
    });
  }

  readv<T extends readonly NodeJS.ArrayBufferView[]>(buffers:T, position?:number|null) {
    return this.#run(async ticket => {
      const {views,length}=readvBuf(buffers);
      const offset=pos(typeof position==="number" ? position : null);
      const chunk=await readChunk(ticket,length,offset);
      return {bytesRead:scatter(chunk,views),buffers};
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
  createWriteStream(options:CreateWriteStreamOptions={}) {
    return createWriteStream(null,{...options,fd:this});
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
    this.emit(closing);
    this.emit("close");
    return this.#closePromise;
  }
}

export function discardFile(ticket: FileTicket): void {
  // No caller owns this handle or awaits an ACK. Admission still needs
  // to fail synchronously so the cleanup queue can retain an unsent ticket.
  transmit({kind:"file",id:ticket.id,op:"close",request:nextRequestId++});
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

// Writable supplies backpressure and serializes chunks. Neither a pathname
// nor an integer descriptor can select a file from the worker realm.
export class WriteStream extends Writable {
  readonly #handle: FileHandle;
  readonly #lease: Lease;
  readonly #flush: boolean;
  readonly #retire = () => this.destroy();
  #pending: Promise<void> | undefined;
  #position: number | null;
  #written = 0;
  fd: number | null;

  constructor(_path: unknown, options:CreateWriteStreamOptions={}) {
    const {fd, encoding, start, highWaterMark, emitClose, autoClose, flush, signal, fs} = options;
    if (!(fd instanceof FileHandle) || !leases.has(fd)) throw makeError("EACCES","Transferred FileHandle required");
    if (fs != null) throw makeError("ERR_METHOD_NOT_IMPLEMENTED","Cannot replace a FileHandle provider");
    if (start !== undefined && (!Number.isSafeInteger(start) || start < 0)) throw makeError("ERR_OUT_OF_RANGE");
    if (flush != null && typeof flush !== "boolean") throw fail("Invalid options.flush");
    if (encoding != null && !Buffer.isEncoding(encoding)) throw fail("Unknown encoding","ERR_INVALID_ARG_VALUE");
    super({highWaterMark:highWaterMark ?? 65536, defaultEncoding:encoding ?? "utf8",
      emitClose:emitClose !== false, autoDestroy:autoClose !== false});
    const lease = leases.get(fd);
    if (!lease) throw makeError("EBADF");
    this.#handle = fd;
    this.#lease = lease;
    this.#flush = flush === true;
    this.#position = start ?? null;
    this.fd = lease.ticket.fd;
    lease.streams++;
    try {
      fd.once(closing,this.#retire);
      // An already-aborted signal can synchronously enter _destroy.
      if (signal !== undefined) addAbortSignal(signal,this);
    } catch (error) {
      fd.off(closing,this.#retire);
      lease.streams--;
      throw error;
    }
  }

  get pending() { return this.fd === null; }
  get bytesWritten() { return this.#written; }
  // Use the same Writable state as the parent FileHandle stream.
  declare readonly _writableState: {autoDestroy:boolean};
  get autoClose() { return this._writableState.autoDestroy; }
  set autoClose(value:boolean) { this._writableState.autoDestroy = !!value; }

  async #write(chunk:Buffer) {
    const length = chunk.length;
    let offset = 0;
    while (offset < length) {
      if (this.destroyed) throw makeError("ERR_STREAM_DESTROYED");
      const count = Math.min(fileChunk,length-offset);
      const {bytesWritten} = await this.#handle.write(chunk,offset,count,this.#position);
      if (!bytesWritten) throw makeError("EIO","File write made no progress");
      offset += bytesWritten;
      this.#written += bytesWritten;
      if (this.#position !== null) this.#position += bytesWritten;
    }
  }
  override _write(chunk:Buffer,_encoding:BufferEncoding,callback:(error?:Error|null)=>void) {
    this.#pending = this.#write(chunk);
    this.#pending.then(()=>callback(),callback);
  }
  async #finish() {
    try {
      await this.#pending;
      if (this.#flush && this.#handle.fd !== -1) await this.#handle.sync();
    } finally {
      this.#handle.off(closing,this.#retire);
      this.#lease.streams--;
      this.fd = null;
      await this.#handle.close();
    }
  }
  override _destroy(error:Error|null,callback:(error?:Error|null)=>void) {
    this.#finish().then(()=>callback(error),failure=>callback(error ?? failure));
  }

  destroySoon() { return this.end(); }

  close(callback?:()=>void) {
    if (this.closed) {
      if (callback) process.nextTick(callback);
      return;
    }
    if (callback) this.once("close",callback);
    if (this.writableFinished) this.destroy();
    else {
      this.once("finish",this.#retire);
      this.end();
    }
  }
}

export function createWriteStream(path:unknown, options?:CreateWriteStreamOptions) {
  return new WriteStream(path,options);
}
