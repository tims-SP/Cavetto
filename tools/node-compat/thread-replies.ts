// Spec: docs/specs/node-compat.md
// Public messages are clone packets. Only lock, broadcast and direct-thread
// protocol frames may be routed through an intermediate Worker.
import type {Request,Reply} from "./thread-services.ts";
import type {FileReply} from "./thread-file-protocol.ts";
import type {NetReply} from "./thread-net-protocol.ts";
import type {StdioFrame} from "./worker-stdio.ts";
import {encodeMessage} from "./thread-message.ts";

type Backlog={items:string[];size:number};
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
  constructor(
    private readonly direct:ReadonlyMap<number,unknown>,
    private readonly rpc:(op:string,id:number,text:string)=>unknown,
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

  forget(id:number) {
    this.#backlog.delete(id);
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
  #flush(to:number,queue:Backlog) {
    if (queue!==this.#backlog.get(to)) return;
    while(queue.items.length) {
      const text=queue.items[0]!;
      const sent=this.#post(to,text);
      if (sent===undefined) { setTimeout(()=>this.#flush(to,queue),1);return; }
      if (!sent) break;
      queue.size-=text.length;
      queue.items.shift();
    }
    this.#backlog.delete(to);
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
      queue={items:[],size:0};
      this.#backlog.set(target,queue);
      const pending=queue;
      setTimeout(()=>this.#flush(target,pending),1);
    }
    if (queue.items.length>=256 || queue.size+text.length>1048576) {
      throw Object.assign(new Error("Worker service inbox full"),{code:"ENOBUFS"});
    }
    queue.items.push(text);
    queue.size+=text.length;
    return true;
  }
}
