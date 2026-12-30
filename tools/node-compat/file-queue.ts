// Spec: docs/specs/node-compat.md
// Queue bursts of file operations per application, without raising the Rust
// host's ceiling for native jobs or unread binary results.
import {typedBytes} from "./byte-view.ts";

interface Request {
  id:number;
  op:string;
  fd?:number;
  release?:boolean;
  header:string;
  bytes:Uint8Array;
  start:(header:string,input:Uint8Array)=>void;
  reject:(error:unknown)=>void;
}
const maxActive=8;
const maxPending=256;
const maxReleases=128;
const maxBytes=8*1024*1024;

export class FileQueue {
  #active=0;
  #preparing=0;
  #bytes=0;
  #pending:Request[]=[];
  #releases=0;
  #draining=false;
  // Native blocking jobs can finish out of order. In particular, Utf8Stream
  // submits fsync immediately after write and closes in the fsync callback.
  // Only wait on earlier writes to this descriptor. Later writes must not
  // starve a flush, and unrelated files can still use the free slots.
  #writes=new Map<number,number>();
  #ready({id,op,fd}:Request) {
    if(op==="fs.fd.sync" || op==="fs.fd.datasync" || op==="fs.fd.close"){
      for(const [task,target] of this.#writes){
        if(task<id && target===fd)return false;
      }
    }
    return true;
  }
  get pending(){return this.#preparing + this.#pending.length;}

  // Managed closes have their own bounded wait slots. They still share
  // the normal active limit and must wait for earlier descriptor writes.
  get #ordinaryPending(){return this.pending - this.#releases;}

  // Reserve the write before invoking the iterable. Collecting its chunks
  // can itself need file operations, so never hold a native slot here.
  async prepareWrite(
    request: Omit<Request, "bytes"> & {fd: number},
    collect: () => Promise<Uint8Array>,
  ): Promise<void> {
    if (this.#ordinaryPending >= maxPending) {
      throw Object.assign(new Error("File request queue full"), {code: "ENOBUFS"});
    }
    this.#writes.set(request.id, request.fd);
    try {
      this.#preparing++;
      let bytes: Uint8Array;
      try {
        bytes = await collect();
      } finally {
        this.#preparing--;
      }
      this.submit({...request, bytes});
    } catch (error) {
      this.#writes.delete(request.id);
      this.#drain();
      throw error;
    }
  }

  #reserveWrite({op,id,fd}:Request) {
    if(fd!==undefined && (op==="fs.fd.write" || op==="fs.fd.writeFile")){
      this.#writes.set(id,fd);
    }
  }

  #start(request:Request) {
    // beforeStart can read a user-defined signal getter. Reentrant submissions
    // must already see this occupied slot and the ordering of this write.
    this.#active++;
    this.#reserveWrite(request);
    try {
      request.start(request.header,request.bytes);
    } catch (error) {
      this.#active--;
      this.#writes.delete(request.id);
      this.#drain();
      throw error;
    }
  }

  submit(request:Request) {
    if(!this.#draining && this.#active<maxActive && this.#ready(request)){
      this.#start(request);
      return;
    }
    // Account the actual view and copy exactly that range. A subclass can
    // shadow byteLength or its iterator and re-enter during a public read.
    const {header}=request;
    const bytes=typedBytes(request.bytes);
    if(request.release && request.op==="fs.fd.close" && bytes.byteLength===0){
      if(this.#releases>=maxReleases){
        throw Object.assign(new Error("File request queue full"),{code:"ENOBUFS"});
      }
      this.#pending.push({...request,bytes});
      this.#releases++;
      return;
    }
    const cost=bytes.byteLength+header.length*2;
    if(this.#ordinaryPending>=maxPending || this.#bytes+cost>maxBytes) {
      throw Object.assign(new Error("File request queue full"),{code:"ENOBUFS"});
    }
    // Just like immediate submission, capture views before callers can reuse
    // their storage. Serialization also snapshots path and option arguments.
    this.#pending.push({...request,bytes:new Uint8Array(bytes)});
    this.#reserveWrite(request);
    this.#bytes+=cost;
  }
  complete(id:number) {
    this.#writes.delete(id);
    this.#active--;
    this.#drain();
  }
  #drain() {
    if(this.#draining)return;
    this.#draining=true;
    try {
      while(this.#pending.length && this.#active<maxActive) {
        const index=this.#pending.findIndex(request=>this.#ready(request));
        if(index===-1)break;
        const request=this.#pending.splice(index,1)[0]!;
        if(request.release && request.op==="fs.fd.close" && request.bytes.byteLength===0)this.#releases--;
        else this.#bytes-=request.bytes.byteLength+request.header.length*2;
        // A rejected start may have queued more work. Keep draining in the
        // current loop without recursively growing the JS stack.
        try {this.#start(request);}
        catch (error) {request.reject(error);}
      }
    } finally {
      this.#draining=false;
    }
  }
}
