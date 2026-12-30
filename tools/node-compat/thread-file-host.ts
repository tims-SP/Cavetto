// Spec: docs/specs/node-compat.md
import type {FileHandle} from "node:fs/promises";
import {Buffer} from "node:buffer";
import {fileChunk,type FileReply,type FileRequest} from "./thread-file-protocol.ts";

type FileOwner={held:Map<number,FileHandle>; active:number};
const owners=new Map<number,FileOwner>();
const maxInflight=8;

export function attachFile(thread:number,id:number,handle:FileHandle) {
  const owner=owners.get(thread) ?? {held:new Map<number,FileHandle>(),active:0};
  owner.held.set(id,handle);
  owners.set(thread,owner);
}

// Resolve only against the sending thread. Remove a returned handle after
// the parent has reconstructed the whole message, including any aliases.
export function returningFile(thread:number,id:number) {
  return owners.get(thread)?.held.get(id);
}
export function detachFile(thread:number,id:number) {
  owners.get(thread)?.held.delete(id);
}

export class FileHub {
  constructor(private readonly reply:(thread:number,frame:FileReply)=>boolean) {}

  disconnect(thread:number) {
    const owner=owners.get(thread);
    if(!owner) return;
    owners.delete(thread);
    for(const handle of owner.held.values()) void handle.close().catch(()=>{});
    owner.held.clear();
  }

  async accept(thread:number,frame:FileRequest) {
    const owner=owners.get(thread);
    const send=(reply:Omit<FileReply,"kind"|"request">)=>{
      if(owners.get(thread)!==owner) return;
      try {
        if(this.reply(thread,{kind:"file",request:frame.request,...reply})) return;
      } catch { /* Worker inbox closed while the native operation was pending. */ }
      this.disconnect(thread);
    };
    const handle=owner?.held.get(frame.id);
    if(!owner || !handle) return send({error:"EBADF"});
    if(owner.active>=maxInflight && frame.op!=="close") return send({error:"EAGAIN"});
    owner.active++;
    try {
      if(frame.op==="close") {
        owner.held.delete(frame.id);
        await handle.close();
        return send({});
      }
      if(frame.op==="sync" || frame.op==="datasync") {
        if(frame.op==="sync") await handle.sync();
        else await handle.datasync();
        return send({});
      }
      if(frame.op!=="read" && frame.op!=="write") return send({error:"EINVAL"});
      const {position}=frame;
      if(position!==null && (!Number.isSafeInteger(position) || position<0)) return send({error:"EINVAL"});
      if(frame.op==="write") {
        // Bound the encoded frame before decoding. Buffer.from alone accepts
        // truncated or malformed base64 and could silently change file bytes.
        const {data}=frame;
        if(typeof data!=="string" || data.length>fileChunk/3*4) return send({error:"EINVAL"});
        const bytes=Buffer.from(data,"base64");
        if(bytes.toString("base64")!==data) return send({error:"EINVAL"});
        const {bytesWritten}=await handle.write(bytes,0,bytes.length,position);
        return send({bytesWritten});
      }
      const {length}=frame;
      if(!Number.isSafeInteger(length) || length<0 || length>fileChunk) return send({error:"EINVAL"});
      const buffer=Buffer.alloc(length);
      const {bytesRead}=await handle.read(buffer,0,length,position);
      send({data:buffer.subarray(0,bytesRead).toString("base64")});
    } catch(error) {
      send({error:(error as NodeJS.ErrnoException).code || "EIO"});
    } finally {
      owner.active--;
    }
  }
}
