// Spec: docs/specs/node-compat.md
// Bound only in an ordinary Worker bundle. The private control binding has
// access to this owner's child table, never the application NodeHost.
import {control} from "./worker-control.ts";
import {createWorkerBridge} from "./worker-bridge.cjs";
import {ThreadReplies,type DescendantRequest,type DescendantReply} from "./thread-replies.ts";
import type {Request} from "./thread-services.ts";
import type {StdioFrame} from "./worker-stdio.ts";

const bridge=createWorkerBridge(control);
export const {rpc,workerEvents,startWorker,postWorkerMessage,receiveWorkerPort}=bridge;
export const environment=new Map<unknown,unknown>();
const replies=new ThreadReplies(workerEvents,rpc);
const started=new Set<number>();
let upstream:(request:DescendantRequest)=>void;
export function setup(send:typeof upstream) { upstream=send; }

// Only the application owns the file and socket tables. Do not let a
// descendant guess a ticket or impersonate its parent to those tables.
function unsupported():never {
  throw Object.assign(new Error("Nested Workers cannot transfer native handles"),{
    code:"ERR_WORKER_UNSUPPORTED_OPERATION",
  });
}
export {unsupported as postBindings,unsupported as prepareBindings,unsupported as restore};

export function reply(to:number,frame:StdioFrame) { return replies.reply(to,frame); }
export function forward(frame:DescendantReply) { return replies.forward(frame); }
export function service(from:number,frame:Request|DescendantRequest) {
  if (frame.kind==="descendant") {
    if (replies.accept(from,frame)) upstream(frame);
    return;
  }
  upstream({kind:"descendant",id:from,action:"request",request:frame});
}
// A queued release must not outlive the route which originally sent it.
export function owns(id:number) { return started.has(id) || replies.hasRoute(id); }
export function disconnect(id:number) {
  for (const child of replies.forget(id)) upstream({kind:"descendant",id:child,action:"stop"});
  if (started.delete(id)) upstream({kind:"descendant",id,action:"stop"});
}

// Retain the retry only on its direct child entry. Exit already drops
// the entry, and there is no new timer or event-loop reference.
const portRetry=Symbol("Worker port retry");
export function trackPortRetry(id:number, drain:()=>void, blocked:boolean) {
  const child=workerEvents.get(id);
  if (child) child[portRetry]=blocked ? drain : undefined;
}

type Frame=["worker",number,[string,unknown]];
let pending:Frame[]=[];

// Materialize one bounded host batch before any listeners run, as in the
// application pump. A callback receives a separate microtask checkpoint.
export function poll() {
  replies.resume();
  for (const child of workerEvents.values()) child[portRetry]?.();
  if (pending.length || !workerEvents.size) return;
  const batch:Frame[]|null=rpc("worker_poll");
  if (batch?.length) {
    bridge.stageWorkers(batch);
    pending=batch;
  }
}
export function hasRef() {
  for (const entry of workerEvents.values()) if (entry.referenced) return true;
  return false;
}
export function ready() { return pending.length > 0; }
export function runOne() {
  const event=pending.shift();
  if (!event) return;
  const [,id,frame]=event;
  if (frame[0]==="online") {
    started.add(id);
    upstream({kind:"descendant",id,action:"start"});
  }
  bridge.emitWorker(id,frame);
}
