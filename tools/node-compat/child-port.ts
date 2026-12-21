// Spec: docs/specs/node-compat.md
// Bundled only into a predeclared worker entry. No app or OS bindings are installed.
import {exit,exitCode,hasExited,runEntry} from "./worker-exit.ts";
import {installFinalization} from "./process-finalization.ts";
import {control} from "./worker-control.ts";
import {environment} from "./process-env.ts";
export {SHARE_ENV} from "./process-env.ts";
import {EventEmitter} from "node:events";
import {connect,deliver,busy,type CpuReply,type Reply} from "./thread-services.ts";
export {BroadcastChannel} from "./broadcast.ts";
export {locks} from "./web-locks.ts";
export {postMessageToThread} from "./thread-services.ts";
import {netBusy,receiveNet,unpackTransfer,setupNet,sendBack} from "./child-net-channel.ts";
import {filesBusy,receiveFile,setupFiles} from "./worker-files.ts";
import type {FileReply} from "./thread-file-protocol.ts";
import type {NetReply,Transfer} from "./thread-net-protocol.ts";
import {encodeMessage} from "./thread-message.ts";
import {Readable,Writable} from "node:stream";
import {childStdio} from "./worker-stdio.ts";
type CpuRequest = {kind: "cpu"; request: number};

import {unpackWorkerData, type Payload} from "./worker-data.ts";
export {markAsUncloneable,markAsUntransferable,isMarkedAsUntransferable} from "./clone-policy";
type WorkerInput = {filename: string; variables: [string,string][]|null; id: number; name?: string; data: Payload; tickets?: Transfer["tickets"]; environment: [unknown, unknown][]; stdin?: boolean; resourceLimits?: {stackSizeMb?: number}};
const host = globalThis as typeof globalThis & {
  __cavettoThreadInput: WorkerInput;
  __cavettoThreadReceive: (message: unknown) => void;
  __cavettoThreadService: (frame:Reply|NetReply|FileReply|Transfer|CpuRequest)=>void;
  __cavettoThreadTake: () => string;
};
const input = host.__cavettoThreadInput;
export const isMainThread = false;
export const isInternalThread = input.filename==="cavetto:module-hooks";
export const threadName = input.name ?? "WorkerThread";
export const threadId = input.id;
export const resourceLimits: {stackSizeMb?: number} = input.resourceLimits ? {...input.resourceLimits} : {};
const post = control;
process.execPath="/cavetto";
process.argv=[process.execPath,input.filename];
process.env=input.variables===null
  ? environment({},request=>post("env",JSON.stringify(request)))
  : environment(Object.fromEntries(input.variables));
export const workerData = input.tickets
  ? unpackTransfer({kind:"bindings",tickets:input.tickets,data:input.data},control("buffers"),control("keys"))
  : unpackWorkerData(input.data,control("buffers"),control("keys"));
const env = new Map(input.environment);
export function getEnvironmentData(key: unknown) { return env.get(key); }
export function setEnvironmentData(key: unknown, value?: unknown) {
  if (value === undefined) env.delete(key);
  else env.set(key, value);
}
let count = 0;
let closed = false;
let size = 0;
function transmit(kind:"post"|"service",text:string) {
  if (count >= 128 || size + text.length > 262144) throw new Error("Worker outbox full");
  post(kind,text);
  ++count;
  size+=text.length;
}
Object.setPrototypeOf(process,EventEmitter.prototype);
installFinalization(process);
process.exit=exit;
connect(threadId,frame=>transmit("service",encodeMessage(frame)));
setupNet(frame=>transmit("service",encodeMessage(frame)));
setupFiles(frame=>transmit("service",encodeMessage(frame)));
host.__cavettoThreadService=frame=>runEntry(()=>{
  if(frame.kind==="file") return receiveFile(frame);
  if(frame.kind==="net") return receiveNet(frame);
  if(frame.kind==="cpu") return deliverCpu(frame);
  if(frame.kind==="bindings") { parentPort.emit("message",unpackTransfer(frame));return; }
  if(childStdio.interceptChild(frame)) return;
  deliver(frame);
});
function deliverCpu(frame: CpuRequest) {
  let reply: CpuReply;
  try {
    const sample = control("cpu");
    reply = {kind: "cpu", request: frame.request, user: sample.user, system: sample.system};
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    reply = {kind: "cpu", request: frame.request, error: message.startsWith("ENOTSUP") ? message : "EIO: " + message};
  }
  transmit("service", encodeMessage(reply));
}
class ParentPort extends EventEmitter {
  postMessage(value: unknown, transfer: readonly unknown[] = []) {
    if (closed) return;
    if(transfer.length) return sendBack(value,transfer,frame=>transmit("service",encodeMessage(frame)));
    transmit("post",encodeMessage(value));
  }
  close() { closed = true; }
}
export const parentPort = new ParentPort();

/** Worker-side stdio streams. */
class WorkerStdin extends Readable {
  constructor() { super({highWaterMark: 65536}); }
  override _read() { childStdio.resumeChild("stdin"); }
  pushChunk(data: Uint8Array) { return this.push(Buffer.from(data)); }
  endStream() { this.push(null); }
}
class WorkerOutput extends Writable {
  readonly #channel: "stdout" | "stderr";
  constructor(channel: "stdout" | "stderr") {
    super({decodeStrings: false});
    this.#channel = channel;
  }
  override _write(chunk: unknown, encoding: BufferEncoding, callback: (error?: Error | null) => void) {
    try {
      const data = typeof chunk === "string" ? Buffer.from(chunk, encoding) : Buffer.from(chunk as Uint8Array);
      if (childStdio.sendChild(this.#channel, data)) { callback(); return; }
      childStdio.onDrainChild(this.#channel, () => {
        try {
          if (childStdio.sendChild(this.#channel, data)) callback();
          else callback(Object.assign(new Error("Worker output queue full"), {code: "ENOBUFS"}));
        } catch (error) { callback(error as Error); }
      });
    } catch (error) { callback(error as Error); }
  }
}
const stdinEnabled = input.stdin === true;
// Node always exposes process.stdin as a Readable in a worker; when the parent
// did not enable stdin it is already at end-of-input.
const stdinStream = new WorkerStdin();
const stdoutStream = new WorkerOutput("stdout");
const stderrStream = new WorkerOutput("stderr");
childStdio.attachChild("stdin", stdinStream);
if (!stdinEnabled) stdinStream.endStream();
childStdio.setSender(frame => transmit("service", encodeMessage(frame)));
childStdio.setStdinEnabled(stdinEnabled);
// Node exposes worker stdio through the process object, not worker_threads.
Object.defineProperty(process, "stdin", {value: stdinStream, configurable: true, enumerable: true});
Object.defineProperty(process, "stdout", {value: stdoutStream, configurable: true, enumerable: true});
Object.defineProperty(process, "stderr", {value: stderrStream, configurable: true, enumerable: true});
host.__cavettoThreadReceive = message => runEntry(()=>{ parentPort.emit("message", message); });
host.__cavettoThreadTake = () => {
  count = 0;
  size = 0;
  const idle=()=>(closed || !parentPort.listenerCount("message")) && !busy() && !netBusy() && !filesBusy() &&
    !childStdio.stdinWaiting() && childStdio.pendingOutput() === 0;
  if (idle()) runEntry(()=>{process.emit("beforeExit",exitCode())});
  const done=hasExited()||idle();
  if(done&&!hasExited()){
    childStdio.flushChild();
    process.emit("exit",exitCode());
  }
  return JSON.stringify({done,exitCode:exitCode(),messages:[]});
};
