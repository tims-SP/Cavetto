// Spec: docs/specs/node-compat.md
import {channel} from "./diagnostics.ts";
import {EventEmitter} from "node:events";

import type {CpuReply,Request} from "./thread-services.ts";
import type {Returned} from "./thread-net-protocol.ts";
import {postBindings,prepareBindings,restore} from "./thread-net-host.ts";
import {service,disconnect} from "./thread-hub.ts";
import {BroadcastChannel,receiveBroadcast} from "./broadcast.ts";
export {BroadcastChannel};
export {locks} from "./web-locks.ts";
export {postMessageToThread} from "./thread-services.ts";
import {notifyPort,type MessageEvent} from "./message-events.ts";
import {Readable,Writable} from "node:stream";
import {workerStdio} from "./worker-stdio.ts";
export {markAsUncloneable,markAsUntransferable,isMarkedAsUntransferable} from "./clone-policy";
const workerThreadsChannel = channel("worker_threads");
export const isMainThread = true;
export const isInternalThread = false;
export const threadName = "";
export const resourceLimits = {};
export const threadId = 0;
export const parentPort = null;
export const workerData = null;
const environment = new Map<unknown, unknown>();

export function setEnvironmentData(key: unknown, value?: unknown) {
  if (value === undefined) environment.delete(key);
  else environment.set(key, value);
}
export function getEnvironmentData(key: unknown) { return environment.get(key); }

const token = Symbol("MessageChannel");
type Entry = {message: unknown};
const queues = new WeakMap<MessagePort, Entry[]>();

/** Entangled, realm-local ports. Each message is cloned at send time. */
class Port extends EventEmitter {
  #peer: MessagePort | undefined;
  #started = false;
  #referenced = false;
  #scheduled = false;
  #handler: ((event:MessageEvent)=>void)|null=null;
  #errorHandler: ((event:MessageEvent)=>void)|null=null;
  constructor(secret: symbol, peer?: MessagePort) {
    super();
    if (secret !== token) throw invalidPort();
    queues.set(this, []);
    if (peer) {
      this.#peer = peer;
      peer.#peer = this;
    }
    this.on("newListener", name => {
      if (name === "message") { this.ref(); this.start(); }
    });
    this.on("removeListener", name => {
      if (name === "message" && !this.listenerCount("message")) {
        this.unref();
        this.#started = false;
      }
    });
  }
  postMessage(message: unknown, transferList: readonly unknown[] | {transfer?:readonly unknown[]} = []) {
    const list = transferList && "transfer" in transferList ? transferList.transfer : transferList;
    const transfer = Array.from(list as readonly unknown[] ?? []) as Transferable[];
    const peer = this.#peer;
    if (!peer) return;
    const queue = queues.get(peer);
    if (!queue) return;
    if (queue.length >= 4096) throw Object.assign(new Error("Message queue full"), {code: "ENOBUFS"});
    queue.push({message: structuredClone(message,{transfer})});
    peer.#schedule();
  }
  #schedule() {
    if (this.#scheduled || !this.#started || !queues.get(this)?.length) return;
    this.#scheduled = true;
    setImmediate(() => {
      this.#scheduled = false;
      if (!this.#started) return;
      const entry = queues.get(this)?.shift();
      if (!entry) return;
      try { this.emit("message", entry.message); }
      finally { this.#schedule(); }
    });
  }
  #dispatch = (data: unknown) => notifyPort(this,"message",data,this.#handler);
  #dispatchError = (data: unknown) => notifyPort(this,"messageerror",data,this.#errorHandler);
  get onmessageerror() { return this.#errorHandler; }
  set onmessageerror(fn:((event:MessageEvent)=>void)|null) {
    if (this.#errorHandler) this.off("messageerror",this.#dispatchError);
    this.#errorHandler=typeof fn==="function" ? fn : null;
    if (this.#errorHandler) this.on("messageerror",this.#dispatchError);
  }
  set onmessage(fn: ((event:MessageEvent)=>void) | null) {
    if (this.#handler) this.off("message", this.#dispatch);
    this.#handler = typeof fn==="function" ? fn : null;
    if (this.#handler) this.on("message", this.#dispatch);
  }
  get onmessage() { return this.#handler; }
  start() { this.#started = true; this.#schedule(); }
  ref() { this.#referenced = true; }
  unref() { this.#referenced = false; }
  hasRef() { return this.#referenced; }
  close(callback?: () => void) {
    const peer = this.#peer;
    if (!peer) return;
    if (callback) this.once("close", callback);
    for (const port of [this, peer]) {
      port.#peer = undefined;
      port.unref();
      setImmediate(() => {
        queues.delete(port);
        port.emit("close");
      });
    }
  }
}

function invalidPort() {
  return Object.assign(new TypeError("Illegal constructor"),{code:"ERR_CONSTRUCT_CALL_INVALID"});
}
for (const key of ["onmessage","onmessageerror"]) {
  Object.defineProperty(Port.prototype,key,{enumerable:true});
}
type MessagePort=Port;
export const MessagePort=new Proxy(Port,{apply(){throw invalidPort();}});
class Channel {
  readonly port1 = new MessagePort(token);
  readonly port2 = new MessagePort(token, this.port1);
}
export const MessageChannel=new Proxy(Channel,{apply(){
  throw Object.assign(new TypeError("MessageChannel requires new"),{code:"ERR_CONSTRUCT_CALL_REQUIRED"});
}});
for(const [ctor,name] of [[MessagePort,"MessagePort"],[MessageChannel,"MessageChannel"]] as const) {
  Object.defineProperty(ctor,"name",{value:name,configurable:true});
  Object.defineProperty(ctor.prototype,"constructor",{value:ctor,configurable:true,writable:true});
}
export function receiveMessageOnPort(port: MessagePort|BroadcastChannel) {
  if(port instanceof BroadcastChannel) return receiveBroadcast(port);
  if (!(port instanceof MessagePort)) throw Object.assign(new TypeError('The "port" argument must be a MessagePort instance'),{code:"ERR_INVALID_ARG_TYPE"});
  return queues.get(port)?.shift();
}

import {workerEnvironment} from "./process-env.ts";
import {received} from "./argument-errors.ts";
export {SHARE_ENV} from "./process-env.ts";
import {packWorkerData} from "./worker-data.ts";
import {rpc, startWorker, workerEvents} from "./bridge.cjs";
import {encodeMessage} from "./thread-message.ts";

interface Options { env?: unknown; name?: string; workerData?: unknown; eval?: boolean; transferList?: readonly unknown[]; stdin?: boolean; stdout?: boolean; stderr?: boolean; resourceLimits?: unknown }

/** Portable resource limits exposed by Node's worker_threads API. */
export interface ResourceLimits {
  stackSizeMb?: number;
}

/**
 * Node ignores non-object resourceLimits values and non-numeric stackSizeMb
 * entries, falling back to the default 4 MiB stack. Only a finite positive
 * number is forwarded to the child.
 */
function validateResourceLimits(value: unknown): ResourceLimits {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return {stackSizeMb: 4};
  const stack = (value as Record<string, unknown>).stackSizeMb;
  if (typeof stack !== "number" || !Number.isFinite(stack) || stack <= 0) return {stackSizeMb: 4};
  return {stackSizeMb: stack};
}

/** Node stream wrappers over the worker stdio transport. */
class WorkerStdin extends Writable {
  readonly #id: number;
  constructor(id: number) {
    super({decodeStrings: false});
    this.#id = id;
  }
  override _write(chunk: unknown, encoding: BufferEncoding, callback: (error?: Error | null) => void) {
    try {
      const data = typeof chunk === "string" ? Buffer.from(chunk, encoding) : Buffer.from(chunk as Uint8Array);
      if (workerStdio.send(this.#id, "stdin", data)) { callback(); return; }
      workerStdio.onDrain(this.#id, "stdin", () => {
        try {
          if (workerStdio.send(this.#id, "stdin", data)) callback();
          else callback(Object.assign(new Error("Worker stdin queue full"), {code: "ENOBUFS"}));
        } catch (error) { callback(error as Error); }
      });
    } catch (error) { callback(error as Error); }
  }
  override _final(callback: (error?: Error | null) => void) {
    try { workerStdio.end(this.#id, "stdin"); callback(); }
    catch (error) { callback(error as Error); }
  }
}
class WorkerOutput extends Readable {
  readonly #id: number;
  readonly #channel: "stdout" | "stderr";
  constructor(id: number, channel: "stdout" | "stderr") {
    super({highWaterMark: 65536});
    this.#id = id;
    this.#channel = channel;
  }
  override _read() { workerStdio.resume(this.#id, this.#channel); }
  pushChunk(data: Uint8Array) { return this.push(Buffer.from(data)); }
  endStream() { this.push(null); }
}

type CpuSample = {user: number; system: number};
type CpuPending = {resolve: (sample: CpuSample) => void; reject: (error: Error) => void};
let cpuRequest = 0;

/**
 * Node renders coded errors as "TypeError [ERR_CODE]: message". SpiderMonkey's
 * default Error.prototype.toString ignores the code property, so install a
 * non-enumerable toString that preserves name, code and message.
 */
function codedError<T extends Error>(error: T, code: string): T {
  Object.defineProperty(error, "code", {value: code, enumerable: true, writable: true, configurable: true});
  Object.defineProperty(error, "toString", {
    value: () => `${error.name} [${code}]: ${error.message}`,
    enumerable: false,
    writable: true,
    configurable: true,
  });
  return error;
}

// Worker IDs are scoped to this parent and shared with its child ports and message hub.
let nextThreadId = 1;

/** Executes only entries packaged by the host build. Never accepts source text. */
export class Worker extends EventEmitter {
  #id = nextThreadId++;
  #stopping = false;
  readonly #name: string;
  readonly #stdin: WorkerStdin | null;
  readonly #stdout: WorkerOutput;
  readonly #stderr: WorkerOutput;
  readonly #cpuPending = new Map<number, CpuPending>();
  readonly #resourceLimits: ResourceLimits;
  constructor(filename: string, options: Options = {}) {
    super();
    this.#resourceLimits = validateResourceLimits(options.resourceLimits);
    if (typeof filename !== "string") {
      throw Object.assign(new TypeError("Expected a bundled worker path"), {code: "ERR_WORKER_PATH"});
    }
    // Exact lookup in the host's digest-checked worker table. No runtime compilation.
    if(options.eval)filename="[worker eval]\n"+filename;
    if(options.name!=null && typeof options.name!=="string")
      throw Object.assign(new TypeError("Expected a worker name"),{code:"ERR_INVALID_ARG_TYPE"});
    this.#name=options.name?.trim() || "WorkerThread";
    const stdinEnabled = options.stdin === true;
    this.#stdin = stdinEnabled ? new WorkerStdin(this.#id) : null;
    // Node always exposes stdout/stderr Readables; without explicit opt-in the
    // bytes are forwarded to the application's own process streams.
    this.#stdout = new WorkerOutput(this.#id, "stdout");
    this.#stderr = new WorkerOutput(this.#id, "stderr");
    if (options.stdout !== true) this.#forward(this.#stdout, process.stdout);
    if (options.stderr !== true) this.#forward(this.#stderr, process.stderr);
    workerStdio.setSender((id, frame) => {
      rpc("worker_service", id, encodeMessage(frame));
    });
    const value=options.workerData ?? null;
    const list=options.transferList;
    const startup=list?.length ? prepareBindings(value,list) : undefined;
    const {data, buffers, ids} = startup ?? packWorkerData(value);
    const variables=workerEnvironment(options.env,rpc);
    const input = encodeMessage({
      filename,variables,
      id: this.#id, name:this.#name, data, environment: Array.from(environment),
      stdin: stdinEnabled,
      resourceLimits: this.#resourceLimits,
      ...(startup ? {tickets:startup.frame.tickets} : {}),
    });
    startup?.validate();
    startWorker(this.#id, filename, input, ids, buffers, variables===null);
    startup?.commit(this.#id);
    // Register stdio sinks only after the worker actually started.
    workerStdio.attach(this.#id, "stdout", this.#stdout);
    workerStdio.attach(this.#id, "stderr", this.#stderr);
    workerEvents.set(this.#id, Object.assign((kind: string, value: unknown) => {
      if (kind === "service") {
        const frame=value as Request|Returned|CpuReply;
        if (frame.kind === "cpu") {
          const pending = this.#cpuPending.get(frame.request);
          if (pending) {
            this.#cpuPending.delete(frame.request);
            if ("error" in frame) {
              pending.reject(Object.assign(new Error(frame.error), {code: frame.error.startsWith("ENOTSUP") ? "ENOTSUP" : "EIO"}));
            } else {
              pending.resolve({user: frame.user, system: frame.system});
            }
          }
          return;
        }
        if(frame.kind==="returnBindings") return this.emit("message",restore(this.#id,frame));
        if(workerStdio.intercept(this.#id, frame)) return;
        return service(this.#id,frame);
      }
      if (kind === "exit") {
        workerStdio.close(this.#id);
        disconnect(this.#id);
        workerEvents.delete(this.#id);
        for (const pending of this.#cpuPending.values()) {
          pending.reject(Object.assign(new Error("Worker is not running"), {code: "ERR_WORKER_NOT_RUNNING"}));
        }
        this.#cpuPending.clear();
        this.#id = -1;
      }
      this.emit(kind, kind === "error" ? new Error(String(value)) : value);
    },{referenced:true}));
    process.nextTick(() => process.emit("worker", this));
    if (workerThreadsChannel.hasSubscribers) {
      workerThreadsChannel.publish({worker: this});
    }
  }
  /** Forward a worker output stream to an application stream without ending it. */
  #forward(source: WorkerOutput, target: NodeJS.WritableStream) {
    const onData = (chunk: Buffer) => { target.write(chunk); };
    source.on("data", onData);
    source.once("end", () => { source.off("data", onData); });
  }
  #reference(active:boolean) {
    const entry=workerEvents.get(this.#id);
    if(entry && entry.referenced!==active) {
      rpc("worker_ref",this.#id,active);
      entry.referenced=active;
    }
  }
  ref(){this.#reference(true);}
  unref(){this.#reference(false);}
  get threadName(){return this.#id===-1 ? null : this.#name;}
  get threadId() { return this.#id; }
  get resourceLimits(): ResourceLimits {
    if (this.#id === -1) return {};
    return {...this.#resourceLimits};
  }
  get stdin() { return this.#stdin; }
  get stdout() { return this.#stdout; }
  get stderr() { return this.#stderr; }
  postMessage(value: unknown, transferList: readonly unknown[] = []) {
    if (this.#stopping || this.#id===-1) return;
    if (transferList.length) postBindings(this.#id,value,transferList);
    else rpc("worker_post", this.#id, encodeMessage(value));
  }
  /**
   * Sample the worker's own JS thread CPU time. The request travels over the
   * private worker_service channel and is answered by the child's control("cpu")
   * case, never through public messages.
   */
  cpuUsage(prev?: {user: number; system: number}): Promise<{user: number; system: number}> {
    if (prev) {
      if (typeof prev !== "object" || Array.isArray(prev)) {
        throw codedError(new TypeError(`The "prev" argument must be of type object. Received ${received(prev)}`), "ERR_INVALID_ARG_TYPE");
      }
      for (const key of ["user", "system"] as const) {
        const value = prev[key];
        if (typeof value !== "number") {
          throw codedError(new TypeError(`The "prev.${key}" argument must be of type number. Received ${received(value)}`), "ERR_INVALID_ARG_TYPE");
        }
        if (!Number.isFinite(value) || value < 0 || value > Number.MAX_SAFE_INTEGER) {
          throw codedError(new RangeError(`The value of "prev.${key}" is out of range. It must be >= 0 && <= ${Number.MAX_SAFE_INTEGER}. Received ${value}`), "ERR_OUT_OF_RANGE");
        }
      }
    }
    if (process.platform === "sunos") {
      throw Object.assign(new Error("Operation failed: worker.cpuUsage() is not available on SunOS"), {code: "ERR_OPERATION_FAILED"});
    }
    const id = this.#id;
    if (id === -1 || this.#stopping) {
      return Promise.reject(Object.assign(new Error("Worker is not running"), {code: "ERR_WORKER_NOT_RUNNING"}));
    }
    return new Promise((resolve, reject) => {
      if (this.#cpuPending.size >= 64) {
        reject(Object.assign(new Error("Too many pending cpuUsage requests"), {code: "ENOBUFS"}));
        return;
      }
      const request = ++cpuRequest;
      this.#cpuPending.set(request, {
        resolve: (current) => {
          if (!prev) resolve({user: current.user, system: current.system});
          else resolve({user: current.user - prev.user, system: current.system - prev.system});
        },
        reject,
      });
      try {
        if (!rpc("worker_service", id, encodeMessage({kind: "cpu", request}))) {
          this.#cpuPending.delete(request);
          reject(Object.assign(new Error("Worker is not running"), {code: "ERR_WORKER_NOT_RUNNING"}));
        }
      } catch (error) {
        this.#cpuPending.delete(request);
        reject(error instanceof Error ? error : new Error(String(error)));
      }
    });
  }
  async terminate(): Promise<number> {
    if (this.#id === -1) return 0;
    if (!this.#stopping) {
      workerStdio.end(this.#id, "stdin");
      rpc("worker_stop", this.#id);
      this.#stopping = true;
    }
    return new Promise(resolve => this.once("exit", resolve));
  }
}
