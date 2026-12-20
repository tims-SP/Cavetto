// Spec: docs/specs/node-compat.md
// Bundled only into a predeclared worker entry. No app or OS bindings are installed.
import {exit, exitCode, notifyExit} from "./worker-exit.ts";
import {installFinalization} from "./process-finalization.ts";
import {control} from "./worker-control.ts";
import {environment} from "./process-env.ts";
export {SHARE_ENV} from "./process-env.ts";
import {EventEmitter} from "node:events";
import {connect,deliver,busy,type Reply} from "./thread-services.ts";
export {BroadcastChannel} from "./broadcast.ts";
export {locks} from "./web-locks.ts";
export {postMessageToThread} from "./thread-services.ts";
import {netBusy,receiveNet,unpackTransfer,setupNet,sendBack} from "./child-net-channel.ts";
import type {NetReply,Transfer,Ticket} from "./thread-net-protocol.ts";
import {encodeMessage} from "./thread-message.ts";

import {unpackWorkerData, type Payload} from "./worker-data.ts";
export {markAsUncloneable,markAsUntransferable,isMarkedAsUntransferable} from "./clone-policy";
type WorkerInput = {filename: string; variables: [string,string][]|null; id: number; name?: string; data: Payload; tickets?: Ticket[]; environment: [unknown, unknown][]};
const host = globalThis as typeof globalThis & {
  __cavettoThreadInput: WorkerInput;
  __cavettoThreadReceive: (message: unknown) => void;
  __cavettoThreadService: (frame:Reply|NetReply|Transfer)=>void;
  __cavettoThreadTake: () => string;
};
const input = host.__cavettoThreadInput;
export const isMainThread = false;
export const isInternalThread = false;
export const threadName = input.name ?? "WorkerThread";
export const threadId = input.id;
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
host.__cavettoThreadService = frame => {
  if(frame.kind==="net") return receiveNet(frame);
  if(frame.kind==="bindings") { parentPort.emit("message",unpackTransfer(frame));return; }
  deliver(frame);
};
class ParentPort extends EventEmitter {
  postMessage(value: unknown, transfer: readonly unknown[] = []) {
    if (closed) return;
    if(transfer.length) return sendBack(value,transfer,frame=>transmit("service",encodeMessage(frame)));
    transmit("post",encodeMessage(value));
  }
  close() { closed = true; }
}
export const parentPort = new ParentPort();
host.__cavettoThreadReceive = message => { parentPort.emit("message", message); };
let checkingExit = false;
host.__cavettoThreadTake = () => {
  count = 0;
  size = 0;
  const idle = (closed || !parentPort.listenerCount("message")) && !busy() && !netBusy();
  if (idle && !checkingExit) {
    checkingExit = true;
    process.emit("beforeExit", exitCode());
    // Return to SpiderMonkey so promise jobs can install listeners or start services.
    return JSON.stringify({done: false, checkpoint: true, messages: []});
  }
  checkingExit = false;
  if (idle) notifyExit();
  return JSON.stringify({done: idle, exitCode: exitCode(), messages: []});
};
