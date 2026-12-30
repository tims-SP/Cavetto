// Spec: docs/specs/node-compat.md
import {activeBroadcasts,BroadcastChannel,connectBroadcast,enqueueBroadcast,type BroadcastRequest} from "./broadcast.ts";
import {activeLocks,connectLocks,lockResult,locks,type LockRequest,type LockReply} from "./web-locks.ts";
import {Event,EventTarget,MessageEvent,CloseEvent,CustomEvent} from "./message-events.ts";
import {encodeMessage} from "./thread-message.ts";

type Status="FAILED"|"ERRORED"|"TIMEOUT"|"SAME_THREAD"|"OK";
type Delivery={kind:"send";id:number;to:number;text:string};
type Receipt={kind:"receipt";id:number;to:number;status:Status};
export type Request=LockRequest|BroadcastRequest|Delivery|Receipt|{kind:"cancel";id:number};
export type Reply=LockReply|{kind:"data";id:number;value:unknown}|{kind:"message";id:number;from:number;text:string}|{kind:"result";id:number;status:Status};
export type CpuReply={kind:"cpu";request:number;user:number;system:number}|{kind:"cpu";request:number;error:string};
// Messaging timeouts use the realm's original scheduling providers, even if
// application code later replaces global timers or process.uptime.
const schedule = globalThis.setTimeout;
const clear = globalThis.clearTimeout;
const uptime = process.uptime;
let threadId=0;
let send:(req:Request)=>void;
let next=1;
const waiting=new Map<number,(status:Status)=>void>();
let markInternal: ((handle:unknown)=>void)|undefined;
export function connect(id:number,route:typeof send,markTimer?: (handle:unknown)=>void) {
  markInternal=markTimer;
  threadId=id;
  send=route;
  connectLocks(route);
  connectBroadcast(route);
  Object.assign(globalThis,{BroadcastChannel,MessageEvent,CloseEvent,Event,EventTarget,CustomEvent});
  Object.defineProperty(globalThis,"navigator",{value:{locks},configurable:true});
}
export function busy() { return activeLocks() || activeBroadcasts() || waiting.size>0; }
export function deliver(frame:Reply,acceptMessages=true) {
  switch(frame.kind) {
    case "data": return acceptMessages ? enqueueBroadcast(frame.id,frame.value) : undefined;
    case "result": return waiting.get(frame.id)?.(frame.status);
    case "message": {
      let status:Status="FAILED";
      if (acceptMessages) {
        try {
          const value=frame.text===""?undefined:JSON.parse(frame.text);
          if (Reflect.apply(process.emit,process,["workerMessage",value,frame.from])) status="OK";
        } catch { status="ERRORED"; }
      }
      send({kind:"receipt",id:frame.id,to:frame.from,status});
      return;
    }
    default: lockResult(frame);
  }
}
function error(status:Status) {
  const message=status==="SAME_THREAD" ? "Cannot sent a message to the same thread" :
    status==="TIMEOUT" ? "Sending a message to another thread timed out" :
    status==="ERRORED" ? "The destination thread threw an error" : "Cannot find the destination thread or listener";
  return Object.assign(new Error(message),{code:"ERR_WORKER_MESSAGING_"+status});
}
export async function postMessageToThread(to:number,value?:unknown,transfer:readonly unknown[]|number=[],timeout?:number) {
  if(typeof transfer==="number") { timeout=transfer;transfer=[]; }
  if(timeout!==undefined) {
    if(typeof timeout!=="number") throw Object.assign(new TypeError("Invalid timeout"),{code:"ERR_INVALID_ARG_TYPE"});
    if(!(timeout>=0)) throw Object.assign(new RangeError("Invalid timeout"),{code:"ERR_OUT_OF_RANGE"});
    if(typeof schedule!=="function") throw Object.assign(new Error("Worker timers unavailable"),{code:"ENOTSUP"});
  }
  if(to===threadId) throw error("SAME_THREAD");
  if(!Number.isSafeInteger(to)) throw error("FAILED");
  const text=value===undefined && !transfer.length ? "" : encodeMessage(value,transfer);
  const id=next++;
  // The upstream zero-duration atomic wait is already timed out when the
  // message is sent. Delivery still proceeds, but no receipt can win.
  if (timeout === 0) {
    send({kind:"send",id,to,text});
    send({kind:"cancel",id});
    throw error("TIMEOUT");
  }
  let timer:ReturnType<typeof setTimeout>|undefined;
  try {
    await new Promise<void>((resolve,reject)=>{
      waiting.set(id,status=>status==="OK"?resolve():reject(error(status)));
      if (timeout !== undefined && timeout !== Infinity) {
        // A messaging deadline can exceed the public setTimeout range.
        // Never let its overflow fallback turn a long wait into one ms.
        const limit = timeout;
        const start = uptime();
        function arm(ms:number) {
          timer = schedule(check, Math.min(0x7fffffff, Math.ceil(ms)));
          markInternal?.(timer);
        }
        const check = () => {
          const remaining = limit - (uptime() - start) * 1000;
          if (remaining > 0) {
            arm(remaining);
            return;
          }
          reject(error("TIMEOUT"));
          send({kind:"cancel",id});
        };
        arm(limit);
      }
      send({kind:"send",id,to,text});
    });
  } finally {
    waiting.delete(id);
    if(timer!==undefined) clear(timer);
  }
}
