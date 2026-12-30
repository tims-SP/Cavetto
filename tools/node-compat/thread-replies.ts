// Spec: docs/specs/node-compat.md
// Public messages are clone packets. Only lock, broadcast and direct-thread
// protocol frames may be routed through an intermediate Worker.
import type {Request,Reply} from "./thread-services.ts";
import type {FileReply} from "./thread-file-protocol.ts";
import type {NetReply} from "./thread-net-protocol.ts";
import type {StdioFrame} from "./worker-stdio.ts";
import {encodeMessage} from "./thread-message.ts";

const schedule = globalThis.setTimeout, cancel = globalThis.clearTimeout;
// A compact lock failure fits even with the descendant envelope and two
// 16-digit request and thread IDs. Queue accounting uses encoded text length.
const overflowSize=96;
function full():never {
  throw Object.assign(new Error("Worker service inbox full"),{code:"ENOBUFS"});
}
type Backlog={items:string[];size:number;wake:ReturnType<typeof setTimeout>|undefined};
type Response=Reply|NetReply|FileReply|StdioFrame;
export type DescendantRequest={kind:"descendant";id:number;action:"start"|"stop"}
  | {kind:"descendant";id:number;action:"request";request:Request};
export type DescendantReply={kind:"descendant";id:number;reply:Reply};

function routable(frame:Response):frame is Reply {
  switch(frame.kind) {
    case "message": case "result": case "data": case "grant":
    case "state": case "miss": case "stolen": case "overflow": return true;
    default: return false;
  }
}

export class ThreadReplies {
  readonly #routes = new Map<number,number>();
  readonly #backlog = new Map<number,Backlog>();
  readonly #deferred = new Set<number>();
  constructor(
    private readonly direct:ReadonlyMap<number,unknown>,
    private readonly rpc:(op:string,id:number,text:string)=>unknown,
    private readonly iterations?:Set<()=>void>,
    private readonly fileSpace?:(to:number,incoming:number)=>{frames:number;size:number}|undefined,
  ) {}

  // Only the direct child which announced a route can use or retire it.
  // Generation-wide IDs are allocated by the host and never recycled.
  accept(from:number,frame:DescendantRequest) {
    if (!this.direct.has(from) || !Number.isSafeInteger(frame.id) || frame.id <= 0) return false;
    if (frame.action === "start") {
      if (this.#routes.size >= 3 || this.direct.has(frame.id) || this.#routes.has(frame.id)) return false;
      this.#routes.set(frame.id,from);
      return true;
    }
    if (this.#routes.get(frame.id) !== from) return false;
    if (frame.action === "stop") {
      this.#routes.delete(frame.id);
      return true;
    }
    if (frame.action !== "request") return false;
    switch(frame.request.kind) {
      case "join": case "leave": case "broadcast": case "send": case "receipt":
      case "cancel": case "request": case "release": case "withdraw": case "query": return true;
      default: return false;
    }
  }

  hasRoute(id:number) { return this.#routes.has(id); }

  forget(id:number) {
    const wake=this.#backlog.get(id)?.wake;
    this.#backlog.delete(id);
    this.#deferred.delete(id);
    if(!this.#deferred.size) this.iterations?.delete(this.resume);
    if(wake!==undefined) cancel(wake);
    const detached:number[]=[];
    for (const [child,owner] of this.#routes) if (id === owner) {
      this.#routes.delete(child);
      detached.push(child);
    }
    return detached;
  }

  forward(frame:DescendantReply) {
    return routable(frame.reply) && this.reply(frame.id,frame.reply);
  }

  #post(to:number,text:string) {
    try { return Boolean(this.rpc("worker_service",to,text)); }
    catch(error) {
      if ((error as {code?:string}).code==="ENOBUFS") return undefined;
      throw error;
    }
  }
  // A saturated timer provider cannot grant even the existing one-shot
  // retry. Only while blocked, reuse ordinary application or child turns.
  // Snapshot the IDs so a second refusal cannot spin in this same turn.
  readonly resume=()=>{
    if(!this.#deferred.size) return;
    try {
      for(const to of [...this.#deferred]) {
        this.#deferred.delete(to);
        const queue=this.#backlog.get(to);
        if(queue) this.#flush(to,queue);
      }
    } finally {
      if(!this.#deferred.size) this.iterations?.delete(this.resume);
    }
  };
  #arm(to:number,queue:Backlog) {
    try {
      const wake=schedule(()=>{
        queue.wake=undefined;
        this.#flush(to,queue);
      },1);
      // A synchronous async_hooks init listener can disconnect the child.
      if(queue===this.#backlog.get(to)) queue.wake=wake;
      else cancel(wake);
    } catch (error) {
      if (queue!==this.#backlog.get(to)) throw error;
      if ((error as NodeJS.ErrnoException)?.code!=="ENOBUFS") {
        this.#backlog.delete(to);
        throw error;
      }
      this.#deferred.add(to);
      this.iterations?.add(this.resume);
    }
  }
  #flush(to:number,queue:Backlog) {
    if (queue!==this.#backlog.get(to)) return;
    while(queue.items.length) {
      const text=queue.items[0]!;
      let sent:boolean|undefined;
      try { sent=this.#post(to,text); }
      catch (error) {
        this.#backlog.delete(to);
        throw error;
      }
      if (sent===undefined) return this.#arm(to,queue);
      if (!sent) break;
      queue.size-=text.length;
      queue.items.shift();
    }
    this.#backlog.delete(to);
  }

  #remaining(target:number,incoming?:number) {
    const queue=this.#backlog.get(target);
    const reserve=incoming===undefined ? undefined : this.fileSpace?.(target,incoming);
    return {
      frames:256-(queue?.items.length ?? 0)-(reserve?.frames ?? 0),
      size:1048576-(queue?.size ?? 0)-(reserve?.size ?? 0),
    };
  }

  // A later handoff can target a link already filled by other services.
  // Reject before detaching the sender's handle if its replies cannot fit.
  checkFileTransfer(to:number,count:number) {
    if (!count) return;
    const room=this.#remaining(to,count);
    if (room.frames<0 || room.size<0) full();
  }

  // The native inbox has 16 slots. Bound overflow per physical link even
  // when several descendant IDs share the same first hop.
  reply(to:number,frame:Response):boolean {
    const via=this.#routes.get(to);
    const target=via??to;
    if (!this.direct.has(target)) return false;
    let text:string;
    try {
      if (via === undefined) text=encodeMessage(frame);
      else {
        if (!routable(frame)) return false;
        text=encodeMessage({kind:"descendant",id:to,reply:frame} satisfies DescendantReply);
      }
    } catch (error) {
      if (frame.kind==="state") return this.reply(to,{kind:"overflow",id:frame.id});
      throw error;
    }
    let queue=this.#backlog.get(target);
    if (!queue) {
      const sent=this.#post(target,text);
      if (sent!==undefined) return sent;
    }
    const room=this.#remaining(target,frame.kind==="file" ? undefined : 0);
    if (room.frames<1) full();
    // A burst of tiny queries can repeatedly return the same large lock
    // snapshot. Leave room for a rejection in each remaining slot instead
    // of allowing the last successful snapshot to consume the byte budget.
    if (frame.kind==="state" && room.size-text.length<(room.frames-1)*overflowSize) {
      return this.reply(to,{kind:"overflow",id:frame.id});
    }
    if (room.size<text.length) full();
    if (!queue) {
      // Publish the oldest frame before timer initialization can reenter.
      queue={items:[text],size:text.length,wake:undefined};
      this.#backlog.set(target,queue);
      this.#arm(target,queue);
      return queue===this.#backlog.get(target);
    }
    queue.items.push(text);
    queue.size+=text.length;
    return true;
  }
}
