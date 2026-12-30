// Spec: docs/specs/node-compat.md
// This module is only loaded by the native parent, not by the worker bundle.
import {connect,deliver,type Request,type Reply} from "./thread-services.ts";
import {activeBroadcasts,trackBroadcasts} from "./broadcast.ts";
import {portsBusy,trackPorts} from "./message-port.ts";
import {LockHub} from "./web-locks.ts";
import {rpc,workerEvents} from "./bridge.cjs";
import {encodeMessage} from "./thread-message.ts";

import {FileHub} from "./thread-file-host.ts";
import type {FileRequest,FileReply} from "./thread-file-protocol.ts";
import type {StdioFrame} from "./worker-stdio.ts";
import {SocketHub} from "./thread-net-host.ts";
import type {NetRequest,NetReply} from "./thread-net-protocol.ts";

const subscriptions=new Map<number,Map<number,string>>();
const pending=new Map<string,{from:number;to:number;id:number}>();
// The native inbox has 16 slots. Defer a short burst without blocking the
// application event loop or stopping the destination worker.
type Backlog={items:string[];size:number};
const backlog=new Map<number,Backlog>();
function post(to:number,text:string) {
  try { return Boolean(rpc("worker_service",to,text)); }
  catch(error) {
    if ((error as {code?:string}).code==="ENOBUFS") return undefined;
    throw error;
  }
}
function flush(to:number,queue:Backlog) {
  if (queue!==backlog.get(to)) return;
  while(queue.items.length) {
    const text=queue.items[0]!;
    const sent=post(to,text);
    if (sent===undefined) { setTimeout(flush,1,to,queue);return; }
    if (!sent) break;
    queue.size-=text.length;
    queue.items.shift();
  }
  backlog.delete(to);
}
export function reply(to:number,frame:Reply|NetReply|FileReply|StdioFrame):boolean {
  if (to===0) { if(frame.kind==="net" || frame.kind==="stdio" || frame.kind==="file")return false; deliver(frame);return true; }
  if (!workerEvents.has(to)) return false;
  let text:string;
  try { text=encodeMessage(frame); }
  catch (error) {
    if (frame.kind==="state") return reply(to,{kind:"overflow",id:frame.id});
    throw error;
  }
  let queue=backlog.get(to);
  if (!queue) {
    const sent=post(to,text);
    if (sent!==undefined) return sent;
    queue={items:[],size:0};
    backlog.set(to,queue);
    setTimeout(flush,1,to,queue);
  }
  if (queue.items.length>=256 || queue.size+text.length>1048576) {
    throw Object.assign(new Error("Worker service inbox full"),{code:"ENOBUFS"});
  }
  queue.items.push(text);
  queue.size+=text.length;
  return true;
}
const locks=new LockHub(reply);
const sockets=new SocketHub(reply);
const files=new FileHub(reply);
export function service(from:number,frame:Request|NetRequest|FileRequest) {
  switch(frame.kind) {
    case "net": return sockets.accept(from,frame);
    case "file": return void files.accept(from,frame);
    case "join": {
      const channels=subscriptions.get(from)??new Map<number,string>();
      channels.set(frame.id,frame.name);
      subscriptions.set(from,channels);
      return;
    }
    case "leave": subscriptions.get(from)?.delete(frame.id);return;
    case "broadcast":
      for(const [owner,channels] of subscriptions) {
        if(owner===from) continue;
        for(const [id,name] of channels) if(name===frame.name) {
          reply(owner,{kind:"data",id,value:owner===0?structuredClone(frame.value):frame.value});
        }
      }
      return;
    case "send": {
      const key=from+":"+frame.id;
      if(pending.size<512) {
        pending.set(key,{from,to:frame.to,id:frame.id});
        if(reply(frame.to,{kind:"message",from,id:frame.id,text:frame.text})) return;
        pending.delete(key);
      }
      reply(from,{kind:"result",id:frame.id,status:"FAILED"});
      return;
    }
    case "receipt": {
      const key=frame.to+":"+frame.id;
      if(pending.get(key)?.to!==from) return;
      pending.delete(key);
      reply(frame.to,{kind:"result",id:frame.id,status:frame.status});
      return;
    }
    case "cancel": pending.delete(from+":"+frame.id);return;
    default: locks.accept(from,frame);
  }
}
export function disconnect(id:number) {
  sockets.disconnect(id);
  files.disconnect(id);
  subscriptions.delete(id);
  backlog.delete(id);
  locks.remove(id);
  for (const [key,entry] of pending) {
    if(entry.to===id || entry.from===id) pending.delete(key);
    if(entry.to===id) reply(entry.from,{kind:"result",id:entry.id,status:"FAILED"});
  }
}
// Both kinds of channel share a generation-owned event-loop reference.
// Dropping the last broadcast must not also unref an active MessagePort.
function updateReference() { rpc("broadcast_ref",0,activeBroadcasts() || portsBusy()); }
trackBroadcasts(updateReference);
trackPorts(updateReference);
connect(0,frame=>service(0,frame));
