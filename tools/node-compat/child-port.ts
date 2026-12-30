// Spec: docs/specs/node-compat.md
// Bundled only into a predeclared worker entry. No app or OS bindings are installed.
import {exit, exitCode, notifyExit} from "./worker-exit.ts";
import {installFinalization} from "./process-finalization.ts";
import {control} from "./worker-control.ts";
import {environment} from "./process-env.ts";
export {SHARE_ENV} from "./process-env.ts";
import {EventEmitter} from "node:events";
import {Buffer} from "node:buffer";
import {connectPort,emitTransferred,MessageChannel,MessagePort,portsBusy,portStarted,type PortDelivery} from "./message-port.ts";
import {PortLinks,type PortOffer,type PortClosure} from "./thread-port.ts";
export {MessageChannel,MessagePort,receiveMessageOnPort} from "./message-port.ts";
import {connect,deliver,busy,type CpuReply,type Reply,type Request} from "./thread-services.ts";
export {BroadcastChannel} from "./broadcast.ts";
export {locks} from "./web-locks.ts";
export {postMessageToThread} from "./thread-services.ts";
import {netBusy,receiveNet,unpackTransfer,discardTicket,setupNet,sendBack,type CleanupItem} from "./child-net-channel.ts";
import {filesBusy,receiveFile,setupFiles} from "./worker-files.ts";
import type {DescendantReply,DescendantRequest} from "./thread-replies.ts";
import type {FileReply} from "./thread-file-protocol.ts";
import type {NetReply,Transfer} from "./thread-net-protocol.ts";
import {
  encodeMessage, packOrdinaryMessage, validateWorkerBuffers, workerMessageError,
  workerTransfers, type WorkerTransfer,
} from "./thread-message.ts";
import {StdioReader, StdioWriter, type StdioFrame} from "./worker-stdio.ts";
type CpuRequest = {kind: "cpu"; request: number};

import {restoreOrdinaryMessage, unpackWorkerData, type Payload} from "./worker-data.ts";
export {markAsUncloneable,markAsUntransferable,isMarkedAsUntransferable} from "./clone-policy";
type WorkerInput = {filename: string; variables: [string,string][]|null; id: number; name?: string; data: Payload; tickets?: Transfer["tickets"]; ports?:number[]; environment?: [unknown, unknown][]; stdin?: boolean; resourceLimits?: {stackSizeMb?: number}};
const host = globalThis as typeof globalThis & {
  __cavettoThreadInput: WorkerInput;
  __cavettoThreadReceive: (message: unknown) => void;
  __cavettoThreadMessageError: () => void;
  __cavettoThreadService: (frame:Reply|NetReply|FileReply|Transfer|StdioFrame|CpuRequest|PortOffer|PortClosure|DescendantReply)=>void;
  __cavettoThreadTake: () => string;
};
const input = host.__cavettoThreadInput;
export const isMainThread = false;
export const isInternalThread = input.filename==="cavetto:module-hooks";
declare const __CAVETTO_INTERNAL_LOADER__: boolean;
const timers: typeof import("./thread-timers.ts") | undefined =
  __CAVETTO_INTERNAL_LOADER__ || isInternalThread ? undefined : require("./thread-timers.ts");
if (timers) {
  // The engine only accepts a value. Reuse the public transfer and mark
  // checks before enabling local MessageChannels in the ordinary realm.
  require("./blob-storage.ts").installBlobClone(__CAVETTO_INTERNAL_LOADER__ ? undefined : require("./histogram.ts").cloneHistogram);
  Object.assign(globalThis,{MessageChannel,MessagePort});
}
export const threadName = input.name ?? "WorkerThread";
export const threadId = input.id;
export const resourceLimits: {stackSizeMb?: number} = input.resourceLimits ? {...input.resourceLimits} : {};
const post = control;
process.execPath="/cavetto";
process.argv=[process.execPath,input.filename];
process.env=input.variables===null
  ? environment({},request=>post("env",JSON.stringify(request)))
  : environment(Object.fromEntries(input.variables));
const outboxLimit = 128;
const inboxLimit = 16;
// Startup can own unused tickets before the service providers are installed.
type LockCleanup={kind:"release"|"withdraw"; id:number; owner:number|undefined};
type Retirement=CleanupItem|LockCleanup;
const retiring: Retirement[] = [];
let retirementFailure:Error|undefined;
const uptime = process.uptime;
const retryLimit = 10;
let retryAt = 0, retries = 0;
let count = 0;
let size = 0;
let exiting = false;
const links = new PortLinks(-1,
  text => { if (exiting) return false; transmit("service",text); return true; },
  (packet,buffers) => { postPacket(packet,buffers,packet[0]); return true; },
  id => timers && !exiting ? control("receive",id) : undefined);
function startupMessage() {
  const buffers = control("buffers"), keys = control("keys");
  const offer = input.ports && timers
    ? links.accept({kind:"ports",ids:input.ports,data:input.data},buffers,keys)
    : input.tickets && unpackTransfer({kind:"bindings",tickets:input.tickets,data:input.data},retire,buffers,keys);
  if (!offer) return unpackWorkerData(input.data,buffers,keys);
  offer.releaseUnused();
  return offer.message;
}
const decoded = startupMessage();
// Loader and legacy bundles carry their environment in JSON. Ordinary
// Workers clone both fields together, including nested Worker generations.
const snapshot = input.environment === undefined
  ? decoded as {value:unknown;environment:Map<unknown,unknown>}
  : {value:decoded,environment:input.environment};
export const workerData = snapshot.value;
const descendants:typeof import("./worker-child-provider.ts")|undefined =
  __CAVETTO_INTERNAL_LOADER__ || !timers ? undefined : require("./worker-child-provider.ts");
const env = descendants?.environment ?? new Map<unknown,unknown>();
for (const [key,value] of snapshot.environment) env.set(key,value);
export const Worker:typeof import("./worker-instance.ts").Worker|undefined =
  __CAVETTO_INTERNAL_LOADER__ || !descendants ? undefined : require("./worker-instance.ts").Worker;
export function getEnvironmentData(key: unknown) { return env.get(key); }
export function setEnvironmentData(key: unknown, value?: unknown) {
  if (value === undefined) env.delete(key);
  else env.set(key, value);
}
let closed = false;
let checkingExit = false;
function full():never {
  throw Object.assign(new Error("Worker outbox full"),{code:"ENOBUFS"});
}
function transmit(kind:"post"|"service",text:string) {
  const bytes = Buffer.byteLength(text);
  if (count >= outboxLimit || size + bytes > 262144 || post(kind,text) === false) full();
  ++count;
  size += bytes;
}
function postPacket(snapshot:unknown,buffers:ArrayBuffer[],endpoint?:number) {
  if (count >= outboxLimit || size >= 262144) full();
  const bytes = endpoint === undefined
    ? post("post_clone",snapshot,262144 - size,...buffers)
    : post("post_port_clone",snapshot,262144 - size,endpoint,...buffers);
  if (bytes === -1) throw workerMessageError();
  if (bytes < 0) full();
  count++;
  size += bytes;
}
if (timers) Object.defineProperty(host,"__cavettoThreadReceivePort",{
  value:(packet:unknown) => {
    if (exiting) return;
    const offer = links.deliver(packet);
    if (offer) receivePort({kind:"ports",offer});
  },
});
Object.setPrototypeOf(process,EventEmitter.prototype);
installFinalization(process);
process.exit=exit;
function sendService(frame:Request|DescendantRequest) {
  const text=encodeMessage(frame);
  try { transmit("service",text); }
  catch (error) {
    // A completed callback has no remaining JS owner to release its lock.
    // Queue only the unadmitted teardown, never a request or user payload.
    const request=frame.kind==="descendant" ?
      (frame.action==="request" ? frame.request : undefined) : frame;
    if (!timers || exiting || (error as NodeJS.ErrnoException)?.code!=="ENOBUFS" ||
        (request?.kind!=="release" && request?.kind!=="withdraw")) throw error;
    retire([{kind:request.kind,id:request.id,owner:frame.kind==="descendant"?frame.id:undefined}]);
  }
}
connect(threadId,sendService,timers?.markInternal);
setupNet(frame=>transmit("service",encodeMessage(frame)),ticket=>retire([ticket]));
setupFiles(frame=>transmit("service",encodeMessage(frame)),ticket=>retire([ticket]));
descendants?.setup(sendService);
host.__cavettoThreadService = frame => {
  if (frame.kind==="descendant") return void descendants?.forward(frame);
  if(frame.kind==="file") return receiveFile(frame);
  if(frame.kind==="net") return receiveNet(frame);
  if(frame.kind==="cpu") return deliverCpu(frame);
  if (frame.kind === "bindings") return receivePort(frame);
  if (frame.kind === "closePorts") return links.retire(frame.ids);
  if (frame.kind === "ports") {
    if (!timers || closed || exiting) return links.discard(frame.ids);
    // Bind before queuing the parent message so following port packets
    // have a destination even while parentPort has no listener.
    return receivePort({kind:"ports",offer:links.accept(frame)});
  }
  if (frame.kind === "stdio") {
    if (frame.channel === "stdin") stdinStream.receive(frame);
    else {
      const stream = frame.channel === "stdout" ? stdoutStream : stderrStream;
      if ("closed" in frame) stream.disconnect();
      else if ("ack" in frame) stream.acknowledge();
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
export const parentPort = connectPort({
  postMessage(value: unknown, transfer: WorkerTransfer = []) {
    if (closed) return;
    const {buffers,handles} = workerTransfers(transfer);
    if (closed) return;
    if (handles.length) {
      if (timers && links.send(value,handles,buffers,()=>!closed)) return;
      if (buffers.length) throw workerMessageError();
      return sendBack(value,handles,frame=>transmit("service",encodeMessage(frame)));
    }
    // Loader registration is a synchronous, private JSON exchange.
    if (isInternalThread) return transmit("post",encodeMessage(value,buffers));
    if (count >= outboxLimit || size >= 262144) full();
    const snapshot = packOrdinaryMessage(value,262144 - size);
    // An enumerable getter may itself have sent messages or closed the port.
    if (closed) return;
    validateWorkerBuffers(buffers);
    postPacket(snapshot,buffers);
  },
  close() { closed = true; },
  receive() {
    if (closed || exiting) return;
    const entry = waiting.shift();
    if (entry) return entry.kind === "message" ? {message:entry.value} : unpack(entry);
    // Both probes are head-only and cannot consume a service frame, a
    // different endpoint's packet or a later message ahead of either.
    if (timers) {
      const entry = control("receive");
      return entry ? {message:restoreOrdinaryMessage(entry.message)} : links.receiveOffer();
    }
  },
});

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
type Incoming = Transfer | {kind:"message"; value:unknown} | {kind:"ports"; offer:PortDelivery};
const waiting: Incoming[] = [];
function drop(entry:Incoming) {
  if (entry.kind === "ports") return entry.offer.discard();
  if (entry.kind === "message") return;
  if (!timers) {
    for (const ticket of entry.tickets) discardTicket(ticket);
    return;
  }
  retire(entry.tickets);
}
function retire(tickets:Retirement[]) {
  // Each teardown uses one service frame. Never adopt a discarded
  // transfer, or rely on a JS finalizer to return a file or socket.
  if (retiring.length + tickets.length > inboxLimit * outboxLimit) {
    // A terminal overflow disconnects the owner and releases all leases.
    retirementFailure ??= Object.assign(new Error("Worker transfer backlog full"), {code:"ENOBUFS"});
    throw retirementFailure;
  }
  retiring.push(...tickets);
}
function retirementDelay() {
  if (!retiring.length || retries > retryLimit) return -1;
  return retryAt ? Math.max(0,Math.ceil(retryAt - uptime()*1000)) : 0;
}
function drainTickets() {
  // The native outbox can still hold an older turn. Retire only the
  // admitted prefix, preserving the remaining tickets in their FIFO.
  if (!retiring.length || exiting || retirementDelay() > 0) return;
  // Once deadline retries run out, a callback may send a reply on every
  // subsequent turn. Use only the remaining frame and byte allowance.
  if (count && (retries <= retryLimit || count >= outboxLimit)) return;
  let sent = 0;
  try {
    while (count < outboxLimit && sent < retiring.length) {
      const item=retiring[sent]!;
      if ("owner" in item) {
        const {kind,id,owner}=item;
        const request={kind,id};
        if (owner===undefined) transmit("service",encodeMessage(request));
        else if (descendants?.owns(owner)) {
          transmit("service",encodeMessage({kind:"descendant",id:owner,action:"request",request}));
        }
      } else discardTicket(item);
      sent++;
    }
    retries = retryAt = 0;
  } catch (error) {
    if (!timers || (error as {code?:string})?.code !== "ENOBUFS") throw error;
    if (sent) retries = 0;
    // Reuse the worker's next deadline. Once the backoff is exhausted,
    // only a normal turn with room in its outbox will retry the release.
    if (retries <= retryLimit) retries++;
    retryAt = retries > retryLimit ? 0 : uptime()*1000 + (1 << (retries-1));
  } finally {
    if (sent) retiring.splice(0,sent);
  }
}
function unpack(entry:Exclude<Incoming,{kind:"message"}>) {
  return entry.kind === "ports" ? entry.offer : unpackTransfer(entry,retire);
}
function dispatch(entry:Incoming) {
  // An explicit start() can consume a message without a listener. Return
  // its tickets before adopting any native file or socket handles.
  if (!parentPort.listenerCount("message")) return drop(entry);
  if (entry.kind !== "message") return emitTransferred(parentPort,unpack(entry));
  parentPort.emit("message",entry.value);
}
function receivePort(entry:Incoming) {
  if (closed || exiting) return drop(entry);
  if (portStarted(parentPort)) {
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
host.__cavettoThreadReceive = message => {
  if (closed || exiting) return;
  if (!isInternalThread) {
    try { message = restoreOrdinaryMessage(message); }
    catch (error) { return void parentPort.emit("messageerror",workerMessageError(error)); }
  }
  receivePort({kind:"message",value:message});
};
host.__cavettoThreadMessageError = () => { if (!closed && !exiting) parentPort.emit("messageerror", workerMessageError()); };
let nextTurn = 0;
if (timers) {
  let firing = false;
  let reservedForCleanup = false;
  Object.defineProperty(host, "__cavettoThreadTimer", {value() {
    if (exiting || firing) return;
    // Reserve at most every other wake for a fresh release budget. More
    // tickets can arrive between wakes, even with an overdue timer.
    reservedForCleanup = retirementDelay() === 0 && !reservedForCleanup;
    if (reservedForCleanup) return;
    firing = true;
    try {
      // Rotate among queued parent messages, due timers and descendants.
      // Run one callback, then recheck after the Promise checkpoint.
      for (let attempt=0; attempt<3; attempt++) {
        const turn=nextTurn;
        nextTurn=(nextTurn+1)%3;
        if (turn===0 && !closed && waiting.length && portStarted(parentPort)) {
          return dispatch(waiting.shift()!);
        }
        if (turn===1 && timers.delay()===0) return timers.runOne();
        if (turn===2 && descendants?.ready()) return descendants.runOne();
      }
    } finally { firing = false; }
  }});
}
function outputPending() {
  return (!stdoutStream.destroyed && stdoutStream.writableLength > 0)
    || (!stderrStream.destroyed && stderrStream.writableLength > 0);
}
host.__cavettoThreadTake = () => {
  // A synchronous receive can catch a cleanup error as messageerror. A
  // terminal ticket overflow still needs the owner's disconnect cleanup.
  if (retirementFailure) throw retirementFailure;
  if (closed || exiting) {
    while (waiting.length) drop(waiting.shift()!);
  }
  drainTickets();
  if (!exiting && count<outboxLimit) links.drainReleases();
  count = 0;
  size = 0;
  if (!exiting) descendants?.poll();
  const receiving = !closed && portStarted(parentPort);
  // A blocked release never keeps the realm alive. Disconnect returns
  // any remaining leases directly through their original owner tables.
  const idle = !exiting && !portsBusy() && (!retiring.length || retries > 0 || !timers)
    && !timers?.hasRef() && !descendants?.hasRef() && !busy() && !netBusy() && !filesBusy()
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
  const ready = (receiving && waiting.length > 0) || descendants?.ready();
  let delay = !exiting && timers ? (ready ? 0 : timers.delay()) : -1;
  const cleanup = retirementDelay();
  if (!exiting && timers && cleanup >= 0 && (delay < 0 || cleanup < delay)) delay = cleanup;
  return JSON.stringify({done: exiting && !outputPending(), exitCode: exitCode(), messages: [],
    timerDelayMs: delay >= 0 ? delay : undefined});
};
