// Spec: docs/specs/node-compat.md
// Bundled only into a predeclared worker entry. No app or OS bindings are installed.
import {exit, exitCode, notifyExit} from "./worker-exit.ts";
import {installFinalization} from "./process-finalization.ts";
import {control} from "./worker-control.ts";
import {environment} from "./process-env.ts";
export {SHARE_ENV} from "./process-env.ts";
import {EventEmitter} from "node:events";
import {notifyPort,type MessageEvent} from "./message-events.ts";
import {connect,deliver,busy,type CpuReply,type Reply} from "./thread-services.ts";
export {BroadcastChannel} from "./broadcast.ts";
export {locks} from "./web-locks.ts";
export {postMessageToThread} from "./thread-services.ts";
import {netBusy,receiveNet,unpackTransfer,discardTransfer,setupNet,sendBack} from "./child-net-channel.ts";
import {filesBusy,receiveFile,setupFiles} from "./worker-files.ts";
import type {FileReply} from "./thread-file-protocol.ts";
import type {NetReply,Transfer} from "./thread-net-protocol.ts";
import {
  encodeMessage, prepareWorkerMessage, validateWorkerBuffers, workerMessageError,
  workerTransfers, type WorkerTransfer,
} from "./thread-message.ts";
import {StdioReader, StdioWriter, type StdioFrame} from "./worker-stdio.ts";
type CpuRequest = {kind: "cpu"; request: number};

import {unpackWorkerData, type Payload} from "./worker-data.ts";
export {markAsUncloneable,markAsUntransferable,isMarkedAsUntransferable} from "./clone-policy";
type WorkerInput = {filename: string; variables: [string,string][]|null; id: number; name?: string; data: Payload; tickets?: Transfer["tickets"]; environment: [unknown, unknown][]; stdin?: boolean; resourceLimits?: {stackSizeMb?: number}};
const host = globalThis as typeof globalThis & {
  __cavettoThreadInput: WorkerInput;
  __cavettoThreadReceive: (message: unknown) => void;
  __cavettoThreadMessageError: () => void;
  __cavettoThreadService: (frame:Reply|NetReply|FileReply|Transfer|StdioFrame|CpuRequest)=>void;
  __cavettoThreadTake: () => string;
};
const input = host.__cavettoThreadInput;
export const isMainThread = false;
export const isInternalThread = input.filename==="cavetto:module-hooks";
declare const __CAVETTO_INTERNAL_LOADER__: boolean;
const timers: typeof import("./thread-timers.ts") | undefined =
  __CAVETTO_INTERNAL_LOADER__ || isInternalThread ? undefined : require("./thread-timers.ts");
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
const outboxLimit = 128;
let count = 0;
let closed = false;
let checkingExit = false;
let exiting = false;
let size = 0;
function transmit(kind:"post"|"service",text:string) {
  if (count >= outboxLimit || size + text.length > 262144) throw new Error("Worker outbox full");
  post(kind,text);
  ++count;
  size+=text.length;
}
Object.setPrototypeOf(process,EventEmitter.prototype);
installFinalization(process);
process.exit=exit;
connect(threadId,frame=>transmit("service",encodeMessage(frame)),timers?.markInternal);
setupNet(frame=>transmit("service",encodeMessage(frame)));
setupFiles(frame=>transmit("service",encodeMessage(frame)));
host.__cavettoThreadService = frame => {
  if(frame.kind==="file") return receiveFile(frame);
  if(frame.kind==="net") return receiveNet(frame);
  if(frame.kind==="cpu") return deliverCpu(frame);
  if (frame.kind === "bindings") return receivePort(frame);
  if (frame.kind === "stdio") {
    if (frame.channel === "stdin") stdinStream.receive(frame);
    else if ("ack" in frame) {
      const stream = frame.channel === "stdout" ? stdoutStream : stderrStream;
      stream.acknowledge();
    }
    return;
  }
  // Service replies can still release resources while final stdio drains.
  deliver(frame, !exiting);
};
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
type PortHandler = ((event:MessageEvent)=>void)|null;
class ParentPort extends EventEmitter {
  // Property subscriptions use the same listener list, reference decision
  // and FIFO as EventEmitter consumers of parentPort.
  #handler:PortHandler=null;
  #errorHandler:PortHandler=null;
  #dispatch = (data:unknown) => notifyPort(this,"message",data,this.#handler);
  #dispatchError = (data:unknown) => notifyPort(this,"messageerror",data,this.#errorHandler);
  get onmessage() { return this.#handler; }
  set onmessage(fn:PortHandler) {
    if (this.#handler) this.off("message",this.#dispatch);
    this.#handler=typeof fn==="function" ? fn : null;
    if (this.#handler) this.on("message",this.#dispatch);
  }
  get onmessageerror() { return this.#errorHandler; }
  set onmessageerror(fn:PortHandler) {
    if (this.#errorHandler) this.off("messageerror",this.#dispatchError);
    this.#errorHandler=typeof fn==="function" ? fn : null;
    if (this.#errorHandler) this.on("messageerror",this.#dispatchError);
  }
  postMessage(value: unknown, transfer: WorkerTransfer = []) {
    if (closed) return;
    const {buffers,handles} = workerTransfers(transfer);
    if (closed) return;
    if(handles.length) return sendBack(value,handles,frame=>transmit("service",encodeMessage(frame)));
    // Loader registration is a synchronous, private JSON exchange.
    if (isInternalThread) return transmit("post",encodeMessage(value,buffers));
    if (count >= outboxLimit || size >= 262144) throw new Error("Worker outbox full");
    const snapshot = prepareWorkerMessage(value,262144 - size);
    // An enumerable getter may itself have sent messages or closed the port.
    if (closed) return;
    if (count >= outboxLimit || size >= 262144) throw new Error("Worker outbox full");
    validateWorkerBuffers(buffers);
    const bytes = post("post_clone",snapshot,262144 - size,...buffers);
    if (bytes === -1) throw workerMessageError();
    if (bytes < 0) throw Object.assign(new Error("Worker outbox full"),{code:"ENOBUFS"});
    count++;
    size += bytes;
  }
  close() { closed = true; }
}
for (const key of ["onmessage","onmessageerror"]) {
  Object.defineProperty(ParentPort.prototype,key,{enumerable:true});
}
export const parentPort = new ParentPort();

function sendStdio(frame: StdioFrame) {
  transmit("service", encodeMessage(frame));
  return true;
}
const stdinStream = new StdioReader("stdin", sendStdio);
const stdoutStream = new StdioWriter("stdout", sendStdio);
const stderrStream = new StdioWriter("stderr", sendStdio);
if (!input.stdin) stdinStream.finish();
// Node exposes worker stdio through the process object, not worker_threads.
Object.defineProperty(process, "stdin", {value: stdinStream, configurable: true, enumerable: true});
Object.defineProperty(process, "stdout", {value: stdoutStream, configurable: true, enumerable: true});
Object.defineProperty(process, "stderr", {value: stderrStream, configurable: true, enumerable: true});
// The owner's 16-entry inbox also carries service replies. A paused port
// cannot stop that queue. Retain at most one inbox of already bounded frames,
// leaving transfer tickets with the owner until an actual listener exists.
const inboxLimit = 16;
type Incoming = Transfer | {kind:"message"; value:unknown};
const waiting: Incoming[] = [];
const retiring: Transfer["tickets"] = [];
function drop(entry:Incoming) {
  if (entry.kind !== "bindings") return;
  if (!timers) return discardTransfer(entry);
  // A ticket needs one service frame. Never adopt it for a discarded
  // message, or rely on a JS finalizer to return a file or socket.
  if (retiring.length + entry.tickets.length > inboxLimit * outboxLimit) {
    // A terminal overflow disconnects the owner and releases all leases.
    throw Object.assign(new Error("Worker transfer backlog full"), {code:"ENOBUFS"});
  }
  retiring.push(...entry.tickets);
}
function dispatch(entry:Incoming) {
  parentPort.emit("message", entry.kind === "bindings" ? unpackTransfer(entry) : entry.value);
}
function receivePort(entry:Incoming) {
  if (closed || exiting) return drop(entry);
  if (parentPort.listenerCount("message")) {
    if (!waiting.length) return dispatch(entry);
    // Fresh input can win the race with an immediate wake. Give this turn
    // to the oldest entry without overtaking it or overflowing a full inbox.
    const oldest = waiting.shift()!;
    waiting.push(entry);
    return dispatch(oldest);
  }
  if (!timers || waiting.length >= inboxLimit) {
    drop(entry);
    if (timers) parentPort.emit("messageerror",workerMessageError(
      Object.assign(new Error("Worker message queue full"),{code:"ENOBUFS"})));
    return;
  }
  waiting.push(entry);
}
host.__cavettoThreadReceive = message => receivePort({kind:"message",value:message});
host.__cavettoThreadMessageError = () => { if (!closed && !exiting) parentPort.emit("messageerror", workerMessageError()); };
let lastPortTurn = false;
if (timers) {
  let firing = false;
  let reservedForCleanup = false;
  Object.defineProperty(host, "__cavettoThreadTimer", {value() {
    if (exiting || firing) return;
    // Reserve at most every other wake for a fresh release budget. More
    // tickets can arrive between wakes, even with an overdue timer.
    reservedForCleanup = retiring.length > 0 && !reservedForCleanup;
    if (reservedForCleanup) return;
    firing = true;
    try {
      // One listener call per owner turn. Alternate with already due timers
      // and recheck after Promise jobs, once() removals and close().
      const due = timers.delay() === 0;
      lastPortTurn = !closed && waiting.length > 0 && parentPort.listenerCount("message") > 0
        && (!lastPortTurn || !due);
      if (lastPortTurn) dispatch(waiting.shift()!);
      else if (due) timers.runOne();
    } finally { firing = false; }
  }});
}
function outputPending() {
  return stdoutStream.writableLength > 0 || stderrStream.writableLength > 0;
}
host.__cavettoThreadTake = () => {
  if (closed || exiting) {
    while (waiting.length) drop(waiting.shift()!);
  }
  if (retiring.length && !count) {
    // Use an otherwise empty turn. A busy outbox requests an immediate
    // cleanup turn below, without taking slots from the next user callback.
    discardTransfer({kind:"bindings",tickets:retiring.splice(0,outboxLimit),data:null});
  }
  count = 0;
  size = 0;
  const listening = !closed && parentPort.listenerCount("message") > 0;
  const idle = !exiting && !listening && !retiring.length
    && !timers?.hasRef() && !busy() && !netBusy() && !filesBusy()
    && !stdinStream.waiting && !outputPending();
  if (idle && !checkingExit) {
    checkingExit = true;
    process.emit("beforeExit", exitCode());
    // Return to SpiderMonkey so promise jobs can install listeners or start services.
    return JSON.stringify({done: false, checkpoint: "beforeExit", messages: []});
  }
  checkingExit = false;
  if (idle) {
    exiting = true;
    notifyExit();
    // Listener jobs run after this return value has been serialized. Read the
    // writable lengths on the next turn, after those jobs can enqueue bytes.
    return JSON.stringify({done: false, checkpoint: "exit", messages: []});
  }
  // Unreferenced timers can run while another operation keeps the Worker
  // alive. Exit listeners and final stdio acknowledgements cannot restart it.
  const ready = retiring.length > 0 || (listening && waiting.length > 0);
  const delay = !exiting && timers ? (ready ? 0 : timers.delay()) : -1;
  return JSON.stringify({done: exiting && !outputPending(), exitCode: exitCode(), messages: [],
    timerDelayMs: delay >= 0 ? delay : undefined});
};
