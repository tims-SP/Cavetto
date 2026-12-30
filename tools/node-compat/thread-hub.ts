// Spec: docs/specs/node-compat.md
// This module is only loaded by the native parent, not by the worker bundle.
import {connect,deliver,type Request,type Reply} from "./thread-services.ts";
import {activeBroadcasts,trackBroadcasts} from "./broadcast.ts";
import {portsBusy,trackPorts} from "./message-port.ts";
import {LockHub} from "./web-locks.ts";
import {iterations,rpc,workerEvents} from "./bridge.cjs";
import {ThreadReplies,type DescendantRequest} from "./thread-replies.ts";

import {FileHub,fileReplySpace} from "./thread-file-host.ts";
import type {FileRequest,FileReply} from "./thread-file-protocol.ts";
import type {StdioFrame} from "./worker-stdio.ts";
import {SocketHub,prepareBindings} from "./thread-net-host.ts";
import {encodeMessage} from "./thread-message.ts";
import {DomError} from "./dom-exception.ts";
import type {NetRequest,NetReply} from "./thread-net-protocol.ts";

const subscriptions=new Map<number,Map<number,string>>();
const pending=new Map<string,{from:number;to:number;id:number}>();
const replies=new ThreadReplies(workerEvents,rpc,iterations,fileReplySpace);
export function postBindings(to:number,value:unknown,list:readonly unknown[]) {
  const prepared=prepareBindings(value,list);
  if(prepared.ids.length || prepared.buffers.length) throw new DomError("Unsupported transfer","DataCloneError");
  const text=encodeMessage(prepared.frame);
  prepared.validate();
  const count=prepared.frame.tickets.filter(ticket=>"file" in ticket).length;
  replies.checkFileTransfer(to,count);
  if(rpc("worker_service",to,text)) prepared.commit(to);
}
export function reply(to:number,frame:Reply|NetReply|FileReply|StdioFrame):boolean {
  if (to===0) { if(frame.kind==="net" || frame.kind==="stdio" || frame.kind==="file")return false; deliver(frame);return true; }
  return replies.reply(to,frame);
}
const locks=new LockHub(reply);
const sockets=new SocketHub(reply);
const files=new FileHub(reply);
export function service(from:number,frame:Request|NetRequest|FileRequest|DescendantRequest):void {
  switch(frame.kind) {
    case "descendant":
      if (!replies.accept(from,frame)) return;
      if (frame.action === "stop") disconnect(frame.id);
      else if (frame.action === "request") service(frame.id,frame.request);
      return;
    case "net": return void sockets.accept(from,frame);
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
        try {
          if(reply(frame.to,{kind:"message",from,id:frame.id,text:frame.text})) return;
        } catch (error) {
          pending.delete(key);
          // A local caller can observe the original exception. A remote
          // sender is already awaiting its receipt and needs a failed reply.
          if(from===0) throw error;
        }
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
  for (const child of replies.forget(id)) disconnect(child);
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
