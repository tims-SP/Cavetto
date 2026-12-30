// Spec: docs/specs/node-compat.md
// Bundled only into a predeclared worker entry. No app or OS bindings are installed.
import {exit, exitCode, notifyExit} from "./worker-exit.ts";
import {installFinalization} from "./process-finalization.ts";
import {control} from "./worker-control.ts";
import {environment} from "./process-env.ts";
export {SHARE_ENV} from "./process-env.ts";
import {EventEmitter} from "node:events";
import {connect,deliver,busy,type CpuReply,type Reply} from "./thread-services.ts";
export {BroadcastChannel} from "./broadcast.ts";
export {locks} from "./web-locks.ts";
export {postMessageToThread} from "./thread-services.ts";
import {netBusy,receiveNet,unpackTransfer,discardTransfer,setupNet,sendBack} from "./child-net-channel.ts";
import {filesBusy,receiveFile,setupFiles} from "./worker-files.ts";
import type {FileReply} from "./thread-file-protocol.ts";
import type {NetReply,Transfer} from "./thread-net-protocol.ts";
import {encodeMessage,prepareWorkerMessage,workerMessageError} from "./thread-message.ts";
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
let count = 0;
let closed = false;
let checkingExit = false;
let exiting = false;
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
connect(threadId,frame=>transmit("service",encodeMessage(frame)),timers?.markInternal);
setupNet(frame=>transmit("service",encodeMessage(frame)));
setupFiles(frame=>transmit("service",encodeMessage(frame)));
host.__cavettoThreadService = frame => {
  if(frame.kind==="file") return receiveFile(frame);
  if(frame.kind==="net") return receiveNet(frame);
  if(frame.kind==="cpu") return deliverCpu(frame);
  if (frame.kind === "bindings") {
    if (closed || exiting) discardTransfer(frame);
    else parentPort.emit("message", unpackTransfer(frame));
    return;
  }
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
class ParentPort extends EventEmitter {
  postMessage(value: unknown, transfer: readonly unknown[] = []) {
    if (closed) return;
    if(transfer.length) return sendBack(value,transfer,frame=>transmit("service",encodeMessage(frame)));
    // Loader registration is a synchronous, private JSON exchange.
    if (isInternalThread) return transmit("post",encodeMessage(value));
    if (count >= 128 || size >= 262144) throw new Error("Worker outbox full");
    const snapshot = prepareWorkerMessage(value,262144 - size);
    // An enumerable getter may itself have sent messages or closed the port.
    if (closed) return;
    if (count >= 128 || size >= 262144) throw new Error("Worker outbox full");
    const bytes = post("post_clone",snapshot,262144 - size);
    count++;
    size += bytes;
  }
  close() { closed = true; }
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
host.__cavettoThreadReceive = message => { if (!closed && !exiting) parentPort.emit("message", message); };
host.__cavettoThreadMessageError = () => { if (!closed && !exiting) parentPort.emit("messageerror", workerMessageError()); };
if (timers) {
  let firing = false;
  Object.defineProperty(host, "__cavettoThreadTimer", {value() {
    if (exiting || firing) return;
    firing = true;
    try { timers.runOne(); }
    finally { firing = false; }
  }});
}
function outputPending() {
  return stdoutStream.writableLength > 0 || stderrStream.writableLength > 0;
}
host.__cavettoThreadTake = () => {
  count = 0;
  size = 0;
  const idle = !exiting && (closed || !parentPort.listenerCount("message"))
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
  const delay = !exiting && timers ? timers.delay() : -1;
  return JSON.stringify({done: exiting && !outputPending(), exitCode: exitCode(), messages: [],
    timerDelayMs: delay >= 0 ? delay : undefined});
};
