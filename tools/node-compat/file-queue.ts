// Spec: docs/specs/node-compat.md
// Queue bursts of file operations per application, without raising the Rust
// host's ceiling for native jobs or unread binary results.
interface Request {
  header:string;
  bytes:Uint8Array;
  start:(header:string,input:Uint8Array)=>void;
  reject:(error:unknown)=>void;
}
const maxActive=8;
const maxPending=256;
const maxBytes=8*1024*1024;

export class FileQueue {
  #active=0;
  #bytes=0;
  #pending:Request[]=[];
  get pending(){return this.#pending.length;}
  submit(request:Request) {
    if(this.#active<maxActive){
      request.start(request.header,request.bytes);
      this.#active++;
      return;
    }
    const {header,bytes}=request;
    const cost=bytes.byteLength+header.length*2;
    if(this.pending>=maxPending || this.#bytes+cost>maxBytes) {
      throw Object.assign(new Error("File request queue full"),{code:"ENOBUFS"});
    }
    // Just like immediate submission, capture views before callers can reuse
    // their storage. Serialization also snapshots path and option arguments.
    this.#pending.push({...request,bytes:Uint8Array.from(bytes)});
    this.#bytes+=cost;
  }
  complete() {
    this.#active--;
    while(this.pending && this.#active<maxActive) {
      const request=this.#pending.shift()!;
      this.#bytes-=request.bytes.byteLength+request.header.length*2;
      try {this.submit(request);}
      catch(error) {request.reject(error);}
    }
  }
}
