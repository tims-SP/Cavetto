// Spec: docs/specs/node-compat.md
import { EventEmitter } from "node:events";
import { Buffer } from "node:buffer";
import { addAbortSignal, finished, Readable, Writable } from "node:stream";
import { Stats } from "./fs-stats.cjs";
import { lengthOption, ownership, permissions, timestamp } from "./fs-metadata.ts";
import { writeStreamChunks } from "./fs-stream-write.ts";
import { destination, readArgs, readOptions } from "./fs-read-args.cjs";
import { activeFileStream, fileWebStream, stopFileStream } from "./fs-web-stream.ts";
import {
  MAX, fail, gatherBytes, pos, readvBuf, scatter, toBytes, writeArgs,
} from "./fs-write-args.cjs";
import { fileChunk, fileInflight, type FileOperation, type FileReply, type FileRequest, type FileTicket } from "./thread-file-protocol.ts";
let transmit: (request:FileRequest)=>void;
let retire: (ticket:FileTicket)=>void;
export function setupFiles(send:typeof transmit, release:typeof retire) {
  transmit=send;
  retire=release;
}

type FileEncoding = BufferEncoding | "buffer";
type ReadFileOptions = FileEncoding | {
  encoding?: FileEncoding | null;
  signal?: AbortSignal;
  buffer?: NodeJS.ArrayBufferView | ((size:number)=>NodeJS.ArrayBufferView);
};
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
  emitClose?: boolean;
  fs?: unknown;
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
      // A close has already detached the handle. Retry only a frame that
      // was never admitted, never a failed reply to an admitted operation.
      if (operation.op === "close" && (error as NodeJS.ErrnoException)?.code === "ENOBUFS") retire(ticket);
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

async function statMetadata(ticket:FileTicket, bigint:boolean) {
  const {metadata} = await send(ticket,{op:"stat",bigint});
  if (!metadata) throw makeError("EIO","Missing descriptor metadata");
  return metadata;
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
// Stop callbacks retain the stream and its handle. They cannot be part of
// the lease retained by the finalizer, or observable as event listeners.
const streamStops = new WeakMap<FileHandle,Set<()=>void>>();

function finishIfIdle(lease:Lease) {
  if (lease.busy || lease.streams || !lease.finishClose) return;
  const finish = lease.finishClose;
  delete lease.finishClose;
  finish();
}

function releaseStream(handle:FileHandle, stop:()=>void) {
  const lease=leases.get(handle);
  const stops=streamStops.get(handle);
  if (!lease || !stops?.delete(stop)) return;
  if (!stops.size) streamStops.delete(handle);
  lease.streams--;
  finishIfIdle(lease);
}

function registerStream(handle:FileHandle, stream:Readable|Writable, stop:()=>void, signal?:AbortSignal) {
  const lease=leases.get(handle);
  if (!lease || lease.finishClose) throw makeError("EBADF");
  const stops=streamStops.get(handle) ?? new Set<()=>void>();
  streamStops.set(handle,stops);
  stops.add(stop);
  lease.streams++;
  try {
    // addAbortSignal can destroy the stream or close the handle synchronously.
    if (signal !== undefined) addAbortSignal(signal,stream);
  } catch (error) {
    releaseStream(handle,stop);
    throw error;
  }
}

// Hold only the lease, never the FileHandle or any of its streams. A pending
// operation can still own the descriptor after the handle becomes unreachable.
const abandoned = new FinalizationRegistry<Lease>(lease => {
  const finish = () => {
    try { discardFile(lease.ticket); }
    catch (error) {
      if ((error as NodeJS.ErrnoException)?.code !== "ENOBUFS") throw error;
      retire(lease.ticket);
    }
  };
  // No stream retaining this handle is reachable. An outstanding IO
  // operation can still hold its numeric lease until the reply arrives.
  lease.streams=0;
  lease.finishClose=finish;
  finishIfIdle(lease);
});
export function returnId(handle:object) {
  const lease=leases.get(handle);
  return lease?.busy===0 && lease.streams===0 && !lease.finishClose && !activeFileStream(handle) ? lease.ticket.id : undefined;
}
export function detach(handle:object) {
  abandoned.unregister(handle);
  leases.delete(handle);
}

const transferred = Symbol("transferred FileHandle");
class FileHandle extends EventEmitter {
  get fd() {return leases.get(this)?.ticket.fd ?? -1;}
  #closePromise: Promise<void> | null = null;

  constructor(token: typeof transferred, ticket: FileTicket) {
    super();
    if (token !== transferred) throw makeError("ERR_ILLEGAL_CONSTRUCTOR");
    const lease:Lease = {ticket,busy:0,streams:0};
    leases.set(this,lease);
    abandoned.register(this,lease,this);
  }

  // Reserve before evaluating any options getters. An attached writer may
  // still need the descriptor for its buffered chunks and final sync.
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
      lease.busy--;
      finishIfIdle(lease);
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
      return {bytesRead:scatter(chunk,views,length),buffers};
    });
  }

  stat(options?:{bigint?:boolean}) {
    return this.#run(async ticket => {
      const bigint=options?.bigint===true;
      return Stats.fromMetadata(await statMetadata(ticket,bigint),{bigint});
    });
  }

  chmod(mode:number|string) {
    return this.#run(async ticket => {
      await send(ticket,{op:"chmod",mode:permissions(mode)});
    });
  }

  chown(uid:number, gid:number) {
    return this.#run(async ticket => {
      ownership(uid,gid);
      await send(ticket,{op:"chown",uid,gid});
    });
  }

  utimes(atime:number|string|Date, mtime:number|string|Date) {
    return this.#run(async ticket => {
      await send(ticket,{op:"utimes",atime:timestamp(atime),mtime:timestamp(mtime)});
    });
  }

  truncate(length=0) {
    return this.#run(async ticket => {
      await send(ticket,{op:"truncate",length:lengthOption(length)});
    });
  }

  sync() { return this.#run(async ticket => { await send(ticket,{op:"sync"}); }); }
  datasync() { return this.#run(async ticket => { await send(ticket,{op:"datasync"}); }); }

  read(buffer:unknown=Buffer.alloc(16384), offset?:unknown, length?:unknown, position?:unknown) {
    return this.#run(async ticket => {
      // Normalize inside the active lease so options getters cannot hand
      // the descriptor to another realm while this read is being prepared.
      const args = readArgs(buffer,offset,length,position);
      if (!args.length) return {bytesRead:0,buffer:args.buffer};
      const chunk = await readChunk(ticket,args.length,args.position);
      if (chunk.length > args.length) throw makeError("EIO","Invalid file read count");
      args.bytes.set(chunk,args.offset);
      return {bytesRead:chunk.length,buffer:args.buffer};
    });
  }

  readFile(options:ReadFileOptions = {}): Promise<Buffer | string> {
    return this.#run(async ticket => {
      const {encoding,signal,buffer} = readOptions(options);
      checkAborted(signal);
      const metadata = await statMetadata(ticket,false);
      checkAborted(signal);
      const size = metadata.file === true ? metadata.size : 0;
      if (typeof size !== "number" || !Number.isSafeInteger(size) || size < 0) throw makeError("EIO");
      if (buffer !== undefined && size > MAX) throw makeError("EFBIG","EFBIG: file too large");
      // The factory sees the full file size, even at a nonzero cursor.
      // The shared helper uses the view's intrinsic offset and byte length.
      const target:Buffer|undefined = buffer === undefined ? undefined : destination(buffer,size);

      const chunks: Buffer[] = [];
      const limit = Math.min(size || (target?.byteLength ?? MAX),MAX);
      let total = 0;
      while (total < limit) {
        checkAborted(signal);
        const length = Math.min(fileChunk,limit-total);
        const chunk = await readChunk(ticket,length,null);
        checkAborted(signal);
        if (!chunk.length) break;
        if (chunk.length > length) throw makeError("EIO","Invalid file read count");
        if (target) target.set(chunk,total);
        else chunks.push(chunk);
        total += chunk.length;
      }
      // Unknown lengths and large files with a nonzero cursor may fill
      // the budget exactly. Preserve the next byte for the next read.
      if ((!size || size > limit) && total === limit) {
        checkAborted(signal);
        const {more} = await send(ticket,{op:"probe"});
        checkAborted(signal);
        if (typeof more !== "boolean") throw makeError("EIO");
        if (more) {
          if (limit === MAX) throw makeError("EFBIG","EFBIG: file too large");
          const name = typeof buffer === "function" ? "options.buffer()" : "options.buffer";
          throw fail("The property '"+name+".byteLength' is too small to contain the entire file. Received "+limit,
            "ERR_INVALID_ARG_VALUE");
        }
      }
      const data = target ? target.subarray(0,total) : Buffer.concat(chunks,total);
      return encoding && Buffer.isEncoding(encoding) ? data.toString(encoding) : data;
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

  readLines(options:CreateReadStreamOptions={}) {
    const {Interface}: typeof import("./readline.ts") = require("./readline.ts");
    return new Interface({input:this.createReadStream(options),crlfDelay:Infinity});
  }
  readableWebStream(options:Parameters<typeof fileWebStream>[1]={}) {
    return fileWebStream(this,options,() => !leases.has(this) ? "closed" : this.#closePromise ? "closing" : undefined);
  }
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
    // Publish one promise before stopping any stream. Stream destruction
    // releases its own reservation before joining this same close.
    abandoned.unregister(this);
    this.#closePromise = new Promise<void>((resolve,reject) => {
      lease.finishClose = () => {
        leases.delete(this);
        send(lease.ticket,{op:"close"}).then(() => resolve(),reject);
      };
    });
    finishIfIdle(lease);
    stopFileStream(this);
    const stops=streamStops.get(this);
    if (stops) for (const stop of stops) stop();
    this.emit("close");
    return this.#closePromise;
  }
}

export function discardFile(ticket: FileTicket): void {
  // No caller owns this handle or awaits an ACK. Admission still needs
  // to fail synchronously so the cleanup queue can retain an unsent ticket.
  transmit({kind:"file",id:ticket.id,op:"close",request:0});
}

export function adoptFile(ticket: FileTicket): FileHandle {
  return new FileHandle(transferred,ticket);
}

// The worker can read only through a transferred lease. An omitted
// start keeps the descriptor's own cursor, including after a prior read.
export class ReadStream extends Readable {
  readonly #handle: FileHandle;
  readonly #retire = () => this.destroy();
  #pending: Promise<unknown> | undefined;
  fd: number | null;
  readonly start: number | undefined;
  readonly end: number;
  pos: number | undefined;
  bytesRead = 0;

  constructor(_path:unknown, options:CreateReadStreamOptions={}) {
    const {fd,encoding,start,end=Infinity,highWaterMark,emitClose,autoClose,signal,fs} = options;
    if (!(fd instanceof FileHandle) || !leases.has(fd)) throw makeError("EACCES","Transferred FileHandle required");
    if (fs != null) throw makeError("ERR_METHOD_NOT_IMPLEMENTED","Cannot replace a FileHandle provider");
    if ((start !== undefined && (!Number.isSafeInteger(start) || start < 0)) ||
        (end !== Infinity && (!Number.isSafeInteger(end) || end < (start ?? 0)))) throw makeError("ERR_OUT_OF_RANGE");
    super({highWaterMark:highWaterMark ?? 65536, encoding:encoding === "buffer" ? undefined : encoding,
      autoDestroy:autoClose !== false, emitClose:emitClose !== false});
    const lease = leases.get(fd);
    if (!lease) throw makeError("EBADF");
    this.#handle = fd;
    this.fd = lease.ticket.fd;
    this.start = this.pos = start;
    this.end = end;
    registerStream(fd,this,this.#retire,signal);
  }

  get pending() { return this.fd === null; }
  declare readonly _readableState: {autoDestroy:boolean};
  get autoClose() { return this._readableState.autoDestroy; }
  set autoClose(value:boolean) { this._readableState.autoDestroy = !!value; }

  #fail(error:unknown) {
    const reason = error instanceof Error ? error : makeError(String(error));
    if (this.autoClose) this.destroy(reason);
    else this.emit("error",reason);
  }
  override _read(size:number) {
    if (this.destroyed || this.#pending) return;
    const length = Math.min(size,fileChunk,this.end - (this.pos ?? this.bytesRead) + 1);
    if (length <= 0) { this.push(null); return; }
    const buffer = Buffer.allocUnsafe(length);
    const pending = this.#handle.read(buffer,0,length,this.pos);
    this.#pending = pending;
    pending.then(({bytesRead}) => {
      this.#pending = undefined;
      if (this.destroyed) return;
      try {
        if (!bytesRead) { this.push(null); return; }
        this.bytesRead += bytesRead;
        if (this.pos !== undefined) this.pos += bytesRead;
        this.push(bytesRead === length ? buffer : Buffer.from(buffer.subarray(0,bytesRead)));
      } catch (error) { this.#fail(error); }
    }, error => {
      this.#pending = undefined;
      if (!this.destroyed) this.#fail(error);
    });
  }

  override _destroy(error:Error|null,done:(error?:Error|null)=>void) {
    // A paused reader also observes FileHandle.close(). Let any active
    // operation settle before releasing this stream's transfer reservation.
    Promise.resolve(this.#pending).catch(failure=>{error ??= failure;}).then(() => {
      this.fd = null;
      releaseStream(this.#handle,this.#retire);
      return this.#handle.close();
    }).then(()=>done(error),failure=>done(error ?? failure));
  }
  close(callback?:(error?:Error|null)=>void) {
    if (typeof callback === "function") finished(this,callback);
    this.destroy();
  }
}

export function createReadStream(path:unknown, options?:CreateReadStreamOptions) {
  return new ReadStream(path,options);
}

// Writable supplies backpressure and serializes chunks. Neither a pathname
// nor an integer descriptor can select a file from the worker realm.
export class WriteStream extends Writable {
  readonly #handle: FileHandle;
  readonly #retire = () => {
    if (this.destroyed) return;
    if (this.writableFinished || this.errored) this.destroy();
    else {
      // Explicit close must release even a writer created with autoClose
      // disabled. A failed write need not emit finish.
      this.autoClose = true;
      this.end();
    }
  };
  #pending: Promise<void> | undefined;
  readonly start: number | undefined;
  pos: number | undefined;
  position: number | null;
  flush: boolean;
  bytesWritten = 0;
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
    this.flush = flush === true;
    this.start = this.pos = start;
    this.position = start ?? null;
    this.fd = lease.ticket.fd;
    registerStream(fd,this,this.#retire,signal);
  }

  get pending() { return this.fd === null; }
  // Use the same Writable state as the parent FileHandle stream.
  declare readonly _writableState: {autoDestroy:boolean};
  get autoClose() { return this._writableState.autoDestroy; }
  set autoClose(value:boolean) { this._writableState.autoDestroy = !!value; }

  async #writeVector(batch:readonly {chunk:Buffer}[]) {
    return writeStreamChunks(this,batch.map(entry=>entry.chunk),fileChunk,()=>({
      method:"writev",
      write:async (views,position)=>(await this.#handle.writev(views,position)).bytesWritten,
    }));
  }
  #begin(pending:Promise<void>, callback:(error?:Error|null)=>void) {
    this.#pending = pending;
    pending.then(()=>{
      this.#pending = undefined;
      callback();
    },error=>{
      this.#pending = undefined;
      callback(error);
    });
  }
  override _write(chunk:Buffer,_encoding:BufferEncoding,callback:(error?:Error|null)=>void) {
    this.#begin(writeStreamChunks(this,[chunk],fileChunk,()=>({
      method:"write",
      write:async (bytes,position)=>(await this.#handle.write(bytes,0,bytes.length,position)).bytesWritten,
    })),callback);
  }
  override _writev(batch:readonly {chunk:Buffer}[],callback:(error?:Error|null)=>void) {
    this.#begin(this.#writeVector(batch),callback);
  }
  async #finish() {
    try {
      try { await this.#pending; }
      finally { if (this.flush) await this.#handle.sync(); }
    } finally {
      this.fd = null;
      releaseStream(this.#handle,this.#retire);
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
    this.#retire();
  }
}

export function createWriteStream(path:unknown, options?:CreateWriteStreamOptions) {
  return new WriteStream(path,options);
}
