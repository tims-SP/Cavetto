// Spec: docs/specs/node-compat.md
import {channel} from "./diagnostics.ts";
import {EventEmitter} from "node:events";

import type {CpuReply,Request} from "./thread-services.ts";
import type {Returned} from "./thread-net-protocol.ts";
import {postBindings,prepareBindings,restore} from "./thread-net-host.ts";
import {service,disconnect,reply} from "./thread-hub.ts";
export {BroadcastChannel} from "./broadcast.ts";
export {MessageChannel,MessagePort,receiveMessageOnPort} from "./message-port.ts";
export {locks} from "./web-locks.ts";
export {postMessageToThread} from "./thread-services.ts";
import {StdioReader, StdioWriter, type StdioFrame} from "./worker-stdio.ts";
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

import {workerEnvironment} from "./process-env.ts";
import {received} from "./argument-errors.ts";
export {SHARE_ENV} from "./process-env.ts";
import {packWorkerData} from "./worker-data.ts";
import {PortLinks,type PortOffer,type PortClosure} from "./thread-port.ts";
import {postWorkerMessage, receiveWorkerPort, rpc, startWorker, workerEvents} from "./bridge.cjs";
import {
  encodeMessage, prepareWorkerMessage, validateWorkerBuffers, workerMessageError,
  workerTransfers, type WorkerTransfer,
} from "./thread-message.ts";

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
  readonly #loader:boolean;
  readonly #ports = new PortLinks(1,
    text => !this.#loader && !this.#stopping && this.#id !== -1 && Boolean(rpc("worker_service",this.#id,text)),
    (packet,buffers) => !this.#loader && !this.#stopping && this.#id !== -1 &&
      Boolean(postWorkerMessage(this.#id,packet,buffers,true)),
    id => !this.#loader && !this.#stopping && this.#id !== -1 ? receiveWorkerPort(this.#id,id) : undefined);
  readonly #name: string;
  readonly #stdin: StdioWriter | null;
  readonly #stdout: StdioReader;
  readonly #stderr: StdioReader;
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
    this.#loader = filename === "cavetto:module-hooks";
    if(options.name!=null && typeof options.name!=="string")
      throw Object.assign(new TypeError("Expected a worker name"),{code:"ERR_INVALID_ARG_TYPE"});
    this.#name=options.name?.trim() || "WorkerThread";
    const stdinEnabled = options.stdin === true;
    const send = (frame: StdioFrame) => !this.#stopping && this.#id !== -1 && reply(this.#id, frame);
    this.#stdin = stdinEnabled ? new StdioWriter("stdin", send) : null;
    // Node always exposes stdout/stderr Readables; without explicit opt-in the
    // bytes are forwarded to the application's own process streams.
    this.#stdout = new StdioReader("stdout", send);
    this.#stderr = new StdioReader("stderr", send);
    if (options.stdout !== true) this.#forward(this.#stdout, process.stdout);
    if (options.stderr !== true) this.#forward(this.#stderr, process.stderr);
    const value=options.workerData ?? null;
    const {handles,buffers:transfer} = workerTransfers(options.transferList ?? [],true);
    if (this.#loader && transfer.length) throw workerMessageError();
    const ports = this.#loader ? undefined : this.#ports.prepare(value,handles);
    const startup = handles.length && !ports ? prepareBindings(value,handles) : undefined;
    const {data, buffers, ids} = ports ?? startup ?? packWorkerData(value);
    const variables=workerEnvironment(options.env,rpc);
    const input = encodeMessage({
      filename,variables,
      id: this.#id, name:this.#name, data, environment: Array.from(environment),
      stdin: stdinEnabled,
      resourceLimits: this.#resourceLimits,
      ...(startup ? {tickets:startup.frame.tickets} : {}),
      ...(ports ? {ports:ports.frame.ids} : {}),
    });
    startup?.validate();
    ports?.validate();
    // Startup option getters may have detached or marked a listed buffer.
    validateWorkerBuffers(transfer,true);
    startWorker(this.#id, filename, input, ids, buffers, variables===null, transfer);
    startup?.commit(this.#id);
    workerEvents.set(this.#id, Object.assign((kind: string, value: unknown) => {
      if (kind === "port") return this.#ports.deliver(value);
      if (kind === "service") {
        const frame=value as Request|Returned|CpuReply|StdioFrame|PortOffer|PortClosure;
        if (frame.kind === "closePorts") return this.#ports.retire(frame.ids);
        if (frame.kind === "ports") {
          const {message} = this.#ports.accept(frame);
          if (!this.emit("message",message)) this.#ports.discard(frame.ids);
          return;
        }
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
        if (frame.kind === "stdio") {
          if (frame.channel === "stdin") {
            if ("ack" in frame) this.#stdin?.acknowledge();
          } else {
            const stream = frame.channel === "stdout" ? this.#stdout : this.#stderr;
            stream.receive(frame);
          }
          return;
        }
        return service(this.#id,frame);
      }
      if (kind === "exit") {
        this.removeAllListeners("message");
        this.removeAllListeners("messageerror");
        this.#ports.disconnect();
        disconnect(this.#id);
        workerEvents.delete(this.#id);
        for (const pending of this.#cpuPending.values()) {
          pending.reject(Object.assign(new Error("Worker is not running"), {code: "ERR_WORKER_NOT_RUNNING"}));
        }
        this.#cpuPending.clear();
        this.#id = -1;
        this.#stdin?.disconnect();
        // Host exit follows the final service frame, including exit listeners.
        this.#stdout.finish();
        this.#stderr.finish();
      }
      if (kind === "messageerror") return this.emit(kind,workerMessageError(value));
      this.emit(kind, kind === "error" ? new Error(String(value)) : value);
      if (kind === "exit") this.removeAllListeners();
    },{referenced:true}));
    ports?.commit();
    process.nextTick(() => process.emit("worker", this));
    if (workerThreadsChannel.hasSubscribers) {
      workerThreadsChannel.publish({worker: this});
    }
  }
  /** Forward a worker output stream to an application stream without ending it. */
  #forward(source: StdioReader, target: NodeJS.WritableStream) {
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
  postMessage(value: unknown, transferList: WorkerTransfer = []) {
    if (this.#stopping || this.#id===-1) return;
    const {buffers,handles} = workerTransfers(transferList);
    if (this.#stopping || this.#id===-1) return;
    if (handles.length) {
      if (!this.#loader && this.#ports.send(value,handles)) return;
      postBindings(this.#id,value,handles);
    }
    else if (this.#loader) rpc("worker_post", this.#id, encodeMessage(value,buffers));
    else {
      const message = prepareWorkerMessage(value);
      validateWorkerBuffers(buffers);
      if (!this.#stopping && this.#id !== -1) postWorkerMessage(this.#id,message,buffers);
    }
  }
  /**
   * Sample the worker's own JS thread CPU time. The request travels over the
   * private worker_service channel and is answered by the child's control("cpu")
   * case, never through public messages.
   */
  cpuUsage(prev?: {user: number; system: number}): Promise<{user: number; system: number}> {
    const baseline: CpuSample = {user: 0, system: 0};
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
        baseline[key] = value;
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
          resolve({user: current.user - baseline.user, system: current.system - baseline.system});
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
  terminate(callback?: (error: null, exitCode: number) => void): Promise<number>;
  terminate(callback?: (error: null, exitCode: number) => void): Promise<number | undefined> {
    this.ref();
    if (typeof callback === "function") {
      process.emitWarning(
        "Passing a callback to worker.terminate() is deprecated. It returns a Promise instead.",
        "DeprecationWarning", "DEP0132");
      if (this.#id === -1) return Promise.resolve(undefined);
      this.once("exit", (exitCode: number) => callback(null, exitCode));
    }
    if (this.#id === -1) return Promise.resolve(undefined);
    if (!this.#stopping) {
      rpc("worker_stop", this.#id);
      this.#stopping = true;
    }
    return new Promise<number>(resolve => this.once("exit", resolve));
  }
}
