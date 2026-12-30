// Spec: docs/specs/node-compat.md
// The child only has access to the service channel and its own tickets.
import {checkTransfer} from "./clone-policy.ts";
import {DomError} from "./dom-exception.ts";
import {packWorkerData,unpackWorkerData} from "./worker-data.ts";
import {adoptFile,detach,discardFile,returnId} from "./worker-files.ts";
import type {NetReply,NetRequest,Returned,Ticket,Transfer,Address} from "./thread-net-protocol.ts";

let send:(frame:NetRequest)=>void;
const receivers=new Map<number,{receive:(frame:NetReply)=>void;referenced:boolean}>();
const held=new WeakMap<BoundSocket,Ticket>();
const pipes=new WeakSet<BoundSocket>();
type NetStop = {kind:"net"; id:number; op:"close"|"destroy"};
export type CleanupItem = Transfer["tickets"][number] | NetStop;
let retire: (ticket:CleanupItem)=>void;
function releaseBound(ticket:Ticket, explicit:boolean) {
  try { send({kind:"net",id:ticket.id,op:"release"}); }
  catch (error) {
    if ((error as NodeJS.ErrnoException)?.code !== "ENOBUFS") throw error;
    // consume() or finalization already removed the only local owner.
    // The bounded cleanup queue retries just the unadmitted service frame.
    retire(ticket);
    if (explicit) throw error;
  }
}
const cleanup=new FinalizationRegistry<Ticket>(ticket=>releaseBound(ticket,false));
export function setupNet(post:typeof send, release:typeof retire) {
  send=post;
  retire=release;
}
export function command(frame:NetRequest) { send(frame); }
export function stopNet(id:number, op:NetStop["op"]) {
  // Active sockets and servers no longer have a held reservation to release.
  // Keep their exact teardown operation in the same bounded service FIFO.
  const frame:NetStop={kind:"net",id,op};
  try { send(frame); }
  catch (error) {
    if ((error as NodeJS.ErrnoException)?.code !== "ENOBUFS") throw error;
    retire(frame);
  }
}
export function route(id:number,receive:(frame:NetReply)=>void,referenced=true) {
  receivers.set(id,{receive,referenced});
}
export function forget(id:number) {receivers.delete(id);}
export function reference(id:number,referenced:boolean) {
  const target=receivers.get(id);
  if(!target || target.referenced===referenced) return;
  send({kind:"net",op:referenced?"ref":"unref",id});
  target.referenced=referenced;
}
export function netBusy() {
  for(const entry of receivers.values()) if(entry.referenced) return true;
  return false;
}
export function receiveNet(frame:NetReply) { receivers.get(frame.id)?.receive(frame); }
export function discardTicket(ticket:CleanupItem):void {
  if ("kind" in ticket) send(ticket);
  else if ("file" in ticket) discardFile(ticket);
  else send({kind:"net",op:"release",id:ticket.id});
}
export function unpackTransfer(frame:Transfer,retire:(tickets:Transfer["tickets"])=>void,buffers:unknown[]=[],keys:unknown[]=[]) {
  const handles=frame.tickets.map(ticket=>{
    if("file" in ticket) return adoptFile(ticket);
    const handle=Object.create(BoundSocket.prototype) as BoundSocket;
    if(typeof ticket.address==="string") pipes.add(handle);
    held.set(handle,ticket);
    cleanup.register(handle,ticket,handle);
    return handle;
  });
  const used = new Set<unknown>();
  function discard(all:boolean) {
    const tickets:Transfer["tickets"] = [];
    handles.forEach((handle,index) => {
      if (!all && used.has(handle)) return;
      const ticket = frame.tickets[index]!;
      if ("file" in ticket) detach(handle);
      else {
        cleanup.unregister(handle);
        held.delete(handle as BoundSocket);
      }
      tickets.push(ticket);
    });
    if (tickets.length) retire(tickets);
  }
  try {
    const message = unpackWorkerData(frame.data,[...handles,...buffers],keys,used);
    // File and socket handles are only accessible through the message.
    // They are never included in a DOM MessageEvent's ports array.
    return {message,ports:[],discard:()=>discard(true),releaseUnused:()=>discard(false)};
  } catch (error) {
    discard(true);
    throw error;
  }
}
export function sendBack(value:unknown,list:readonly unknown[],post:(frame:Returned)=>void) {
  checkTransfer(list);
  const handles=list.map(item=>{
    if(item && typeof item==="object" && returnId(item)!==undefined) return item;
    if(!(item instanceof BoundSocket) || !held.has(item))
      throw new DomError("Expected an unadopted BoundSocket","DataCloneError");
    return item;
  });
  if(new Set(handles).size!==handles.length) throw new DomError("Duplicate transfer","DataCloneError");
  const {data,buffers,ids}=packWorkerData(value,handles);
  if(ids.length || buffers.length!==handles.length) throw new DomError("Unsupported transfer","DataCloneError");
  checkTransfer(handles);
  const returned=handles.map(handle=>{
    if(handle instanceof BoundSocket) return live(handle).id;
    const id=returnId(handle);
    if(id===undefined) throw new DomError("FileHandle is not transferable","DataCloneError");
    return id;
  });
  post({kind:"returnBindings",ids:returned,data});
  for(const handle of handles) {
    if(handle instanceof BoundSocket) consume(handle);
    else detach(handle);
  }
}
function live(handle:BoundSocket) {
  const ticket=held.get(handle);
  if(!ticket) throw Object.assign(Error("The bound socket has already been adopted by a server or socket"),
    {code:"ERR_SOCKET_HANDLE_ADOPTED"});
  return ticket;
}
function consume(handle:BoundSocket) {
  const ticket=live(handle);
  cleanup.unregister(handle);
  held.delete(handle);
  return ticket;
}
export function listenBound(handle:BoundSocket,referenced:boolean) {
  // Reserve against reentrant adoption, then commit only after admission.
  // No service reply can run until this synchronous send returns.
  const ticket=consume(handle);
  try {
    send(referenced ? {kind:"net",id:ticket.id,op:"listen"} :
      {kind:"net",id:ticket.id,op:"listen",referenced:false});
  }
  catch (error) {
    held.set(handle,ticket);
    cleanup.register(handle,ticket,handle);
    throw error;
  }
  return ticket;
}
export function copy(address:Address) {
  return typeof address==="string"?address:{...address};
}
export class BoundSocket {
  constructor() {
    throw Object.assign(Error("Worker requires a transferred socket"),{code:"EACCES"});
  }
  address() {return copy(live(this).address);}
  fd() {return live(this).fd;}
  get isPipe() {return pipes.has(this);}
  close() {releaseBound(consume(this),true);}
}
