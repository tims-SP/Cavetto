// Spec: docs/specs/node-compat.md
// Keep all OS operations on the host-backed net implementation. A worker
// can only act on its own transferred reservations and resulting sockets.
import {attachFile,returningFile,detachFile} from "./thread-file-host.ts";
import {moveFile,transferFd} from "./file-transfer.ts";
import {Buffer} from "node:buffer";
import type {Server,Socket} from "node:net";
import {createServer} from "./net.cjs";
import {BoundSocket,handoff,reserved,release} from "./net-bound.ts";
import {nextId,rpc} from "./bridge.cjs";
import {checkTransfer} from "./clone-policy.ts";
import {DomError} from "./dom-exception.ts";
import {packWorkerData,unpackWorkerData} from "./worker-data.ts";
import {encodeMessage,packWorkerStartup} from "./thread-message.ts";
import {chunkLimit,type Transfer,type Returned,type NetRequest,type NetReply} from "./thread-net-protocol.ts";

type Owner={
  held:Map<number,BoundSocket>;
  servers:Map<number,Server>;
  sockets:Map<number,Socket>;
};
const owners=new Map<number,Owner>();

export function prepareBindings(value:unknown,list:readonly unknown[], environment?:Map<unknown,unknown>) {
  checkTransfer(list);
  const handles=list.map(item=>{
    if(item && typeof item==="object" && transferFd(item)!==undefined) return item;
    if(!(item instanceof BoundSocket) || !reserved(item))
      throw new DomError("Expected an unadopted BoundSocket","DataCloneError");
    return item;
  });
  if(new Set(handles).size!==handles.length) throw new DomError("Duplicate transfer","DataCloneError");
  const {data,buffers,ids}=environment ? packWorkerStartup(value,environment,handles) : packWorkerData(value,handles);
  const binary=buffers.slice(handles.length);
  // A getter traversed during packing could itself consume a handle.
  const tickets=handles.map(handle=>{
    if(!(handle instanceof BoundSocket)) {
      const fd=transferFd(handle);
      if(fd===undefined || fd<0) throw new DomError("FileHandle is not transferable","DataCloneError");
      return {file:true as const,id:nextId(),fd};
    }
    const binding=reserved(handle);
    if(!binding) throw new DomError("Socket already adopted","DataCloneError");
    return {id:nextId(),address:binding.address,fd:binding.fd};
  });
  const frame:Transfer={kind:"bindings",tickets,data};
  function validate() {
    checkTransfer(handles);
    for(const [i,handle] of handles.entries()) {
      const ticket=tickets[i]!;
      const valid="file" in ticket ? transferFd(handle)===ticket.fd :
        handle instanceof BoundSocket && !!reserved(handle);
      if(!valid) throw new DomError("Handle no longer transferable","DataCloneError");
    }
  }
  function commit(to:number) {
    const owner:Owner=owners.get(to)??{held:new Map(),servers:new Map(),sockets:new Map()};
    owners.set(to,owner);
    tickets.forEach((ticket,index)=>{
      const handle=handles[index]!;
      if("file" in ticket) attachFile(to,ticket.id,moveFile(handle));
      else owner.held.set(ticket.id,handoff(handle as BoundSocket));
    });
  }
  return {frame,data,buffers:binary,ids,validate,commit};
}

export function postBindings(to:number,value:unknown,list:readonly unknown[]) {
  const prepared=prepareBindings(value,list);
  if(prepared.ids.length || prepared.buffers.length) throw new DomError("Unsupported transfer","DataCloneError");
  const text=encodeMessage(prepared.frame);
  prepared.validate();
  if(rpc("worker_service",to,text)) prepared.commit(to);
}

export function restore(thread:number,frame:Returned) {
  const owner=owners.get(thread);
  if(!owner || new Set(frame.ids).size!==frame.ids.length)
    throw new DomError("Invalid transfer","DataCloneError");
  // Validate the entire return against this worker before removing any
  // lease. A return without a receiver still consumes the sender's handles.
  const handles=frame.ids.map(id=>{
    const socket=owner.held.get(id);
    if (socket) return {handle:socket,discard:()=>release(socket)};
    const file=returningFile(thread,id);
    if (!file) throw new DomError("Invalid returned handle","DataCloneError");
    return {handle:file,discard:()=>{ void file.close().catch(()=>{}); }};
  });
  const used=new Set<unknown>();
  let message:unknown, decoded=false;
  try {
    message=unpackWorkerData(frame.data,handles.map(entry=>entry.handle),[],used);
    decoded=true;
  } finally {
    for(const id of frame.ids) if(!owner.held.delete(id)) detachFile(thread,id);
    if (!decoded) for(const entry of handles) entry.discard();
  }
  const unused=handles.filter(entry=>!used.has(entry.handle));
  return {
    message,
    discard() { for(const entry of handles) entry.discard(); },
    releaseUnused() { for(const entry of unused) entry.discard(); },
  };
}

export class SocketHub {
  constructor(private readonly reply:(to:number,frame:NetReply)=>boolean) {}
  disconnect(thread:number) {
    const owner=owners.get(thread);
    if(!owner) return;
    owners.delete(thread);
    for(const handle of owner.held.values()) release(handle);
    for(const server of owner.servers.values()) if(server.listening) server.close();
    for(const socket of owner.sockets.values()) socket.destroy();
  }
  accept(thread:number,request:NetRequest) {
    const owner=owners.get(thread);
    if(!owner) return;
    const {id,op}=request;
    const send=(frame:NetReply)=>{
      if(owners.get(thread)!==owner)return false;
      try { if(this.reply(thread,frame)) return true; }
      catch { /* A saturated or terminated worker cannot receive more I/O. */ }
      this.disconnect(thread);
      return false;
    };
    const fail=(id:number,error:unknown)=>{
      const err=error as NodeJS.ErrnoException;
      send({kind:"net",id,event:"error",message:err.message??String(error),code:err.code??"EIO"});
    };
    const listen=(referenced:boolean)=>{
      const handle=owner.held.get(id);
      if(!handle) return;
      owner.held.delete(id);
      const server=createServer({allowHalfOpen:true,pauseOnConnect:true}) as unknown as Server;
      owner.servers.set(id,server);
      server.on("error",error=>fail(id,error));
      server.once("close",()=>{
        owner.servers.delete(id);
        send({kind:"net",id,event:"close"});
      });
      server.on("connection",(socket:Socket)=>{
        if(owners.get(thread)!==owner){socket.destroy();return;}
        const key=nextId();
        owner.sockets.set(key,socket);
        socket.on("error",error=>fail(key,error));
        socket.once("close",()=>{
          owner.sockets.delete(key);
          send({kind:"net",id:key,event:"close"});
        });
        socket.once("end",()=>send({kind:"net",id:key,event:"end"}));
        const endpoint=(address?:string,port?:number,family?:string)=>
          address && port && family ? {address,port,family}:null;
        send({kind:"net",id,event:"connection",socket:key,
          local:endpoint(socket.localAddress,socket.localPort,socket.localFamily),
          remote:endpoint(socket.remoteAddress,socket.remotePort,socket.remoteFamily)});
      });
      try {
        server.listen(handle as unknown as import("node:net").ListenOptions,()=>{
          send({kind:"net",id,event:"listening"});
        });
        if(!referenced) server.unref();
      } catch(error) {
        if(server.listening) {
          server.close();
          fail(id,error);
          return;
        }
        owner.servers.delete(id);
        release(handle);
        fail(id,error);
        send({kind:"net",id,event:"close"});
      }
    };
    const server=owner.servers.get(id);
    const socket=owner.sockets.get(id);
    switch(op) {
      case "release": {
        const handle=owner.held.get(id);
        if(handle) {owner.held.delete(id); release(handle);}
        break;
      }
      case "listen": {
        // Only the optional false flag can change the default reference.
        // The reservation still belongs to the sending thread's held table.
        if(request.referenced!==undefined && request.referenced!==false) {
          return fail(id,Object.assign(new TypeError("Invalid server reference"),{code:"EINVAL"}));
        }
        return listen(request.referenced!==false);
      }
      case "close": server?.close();break;
      case "ref": (server??socket)?.ref();break;
      case "unref": (server??socket)?.unref();break;
      case "destroy": socket?.destroy();break;
      case "end": socket?.end(()=>send({kind:"net",id,event:"finished"}));break;
      case "write": socket?.write(Buffer.from(request.bytes,"base64"),error=>{
        if(error) fail(id,error);
        else send({kind:"net",id,event:"written"});
      });break;
      case "read": {
        if(!socket || socket.destroyed || socket.readableEnded) return;
        const read=()=>{
          if(socket.readableLength) {
            const bytes=socket.read(Math.min(socket.readableLength,chunkLimit)) as Buffer;
            if(bytes) send({kind:"net",id,event:"data",bytes:bytes.toString("base64")});
          } else socket.read(0);
        };
        if(socket.readableLength) read();
        else socket.once("readable",read);
        break;
      }
    }
  }
}
