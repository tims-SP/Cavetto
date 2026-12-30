// Spec: docs/specs/node-compat.md
import {watchAbort} from "./event-abort-listener.ts";
import {channel} from "./diagnostics.ts";
import {DomError} from "./dom-exception.ts";

type Mode="exclusive"|"shared";
type Entry={id:number;name:string;mode:Mode;steal:boolean;ifAvailable:boolean};
type Claim=Entry & {owner:number;withdrawn?:boolean};
type Info={name:string;mode:Mode;clientId:string};
type Snapshot={held:Info[];pending:Info[]};
export type LockRequest=({kind:"request"} & Entry)|{kind:"release"|"query"|"withdraw";id:number};
export type LockReply={kind:"grant"|"miss"|"stolen"|"overflow";id:number}|{kind:"state";id:number;value:Snapshot};
type Queue={held:Claim[];pending:Claim[]};

// A hub belongs to a single application generation. Worker identities come
// from the Rust channel, never from fields supplied by another realm.
export class LockHub {
  #queues=new Map<string,Queue>();
  #count=0;
  #reply:(owner:number,reply:LockReply)=>boolean;
  constructor(reply:(owner:number,reply:LockReply)=>boolean) { this.#reply=reply; }
  #advance(name:string,q:Queue) {
    while(q.pending.length) {
      const first=q.pending[0]!;
      if(q.held.length && (q.held[0]!.mode==="exclusive" || first.mode==="exclusive")) break;
      q.pending.shift();
      if(!first.withdrawn && this.#reply(first.owner,{kind:"grant",id:first.id})) q.held.push(first);
      else this.#count--;
    }
    if(!q.pending.length && !q.held.length) this.#queues.delete(name);
  }
  remove(owner:number,id?:number) {
    const keep=(c:Claim)=>c.owner!==owner || (id!==undefined && id!==c.id);
    for(const [name,q] of this.#queues) {
      const n=q.held.length+q.pending.length;
      q.held=q.held.filter(keep);
      q.pending=q.pending.filter(keep);
      this.#count-=n-q.held.length-q.pending.length;
      this.#advance(name,q);
    }
  }
  accept(owner:number,frame:LockRequest) {
    const {id}=frame;
    if(frame.kind==="withdraw") {
      // Node 24 keeps an aborted waiter visible to query until its turn.
      for(const q of this.#queues.values()) {
        const waiting=q.pending.find(c=>c.owner===owner && c.id===id);
        if(waiting) { waiting.withdrawn=true;return; }
      }
      return this.remove(owner,id);
    }
    if(frame.kind==="release") return this.remove(owner,id);
    if(frame.kind==="query") {
      const info=(c:Claim)=>({name:c.name,mode:c.mode,clientId:`node-${process.pid}-${c.owner}`});
      const value:Snapshot={held:[],pending:[]};
      for (const q of this.#queues.values()) {
        value.held.push(...q.held.filter(c=>c.owner===owner).map(info));
        value.pending.push(...q.pending.filter(c=>c.owner===owner).map(info));
      }
      this.#reply(owner,{kind:"state",id,value});
      return;
    }
    if(frame.kind!=="request") return;
    const {name,mode}=frame;
    const q=this.#queues.get(name)??{held:[],pending:[]};
    if(frame.ifAvailable && (q.pending.length || (q.held.length && (mode==="exclusive" || q.held[0]!.mode==="exclusive")))) {
      this.#reply(owner,{kind:"miss",id});
      return;
    }
    if(this.#count>=1024) {
      this.#reply(owner,{kind:"overflow",id});
      return;
    }
    this.#queues.set(name,q);
    this.#count++;
    const claim={...frame,owner};
    if(frame.steal) {
      for(const old of q.held) this.#reply(old.owner,{kind:"stolen",id:old.id});
      this.#count-=q.held.length;
      q.held.length=0;
      q.pending.unshift(claim);
    } else q.pending.push(claim);
    this.#advance(name,q);
  }
}

const secret=Symbol();
class Lock {
  #name:string;
  #mode:Mode;
  constructor(token:symbol,name:string,mode:Mode) {
    if(token!==secret) throw new TypeError("Illegal constructor");
    this.#name=name;
    this.#mode=mode;
  }
  get name() { return this.#name; }
  get mode() { return this.#mode; }
  get [Symbol.toStringTag]() { return "Lock"; }
}
type Options={mode?:Mode;steal?:boolean;ifAvailable?:boolean;signal?:AbortSignal};
type Callback=(lock:Lock|null)=>unknown;
function unsupported(text:string):never { throw new DomError(text,"NotSupportedError"); }
function publish(stage:string,data:object) {
  const ch=channel("locks.request."+stage);
  if(ch.hasSubscribers) ch.publish(data);
}
let next=1;
let send:(req:LockRequest)=>void;
const pending=new Map<number,(frame:LockReply)=>void>();
export function connectLocks(route:typeof send) { send=route; }
export function activeLocks() { return pending.size>0; }
export function lockResult(frame:LockReply) { pending.get(frame.id)?.(frame); }
class LockManager {
  constructor(token:symbol) { if(token!==secret) throw new TypeError("Illegal constructor"); }
  async query() {
    if(!(this instanceof LockManager)) throw Object.assign(new TypeError('Value of "this" must be of type LockManager'),{code:"ERR_INVALID_THIS"});
    const id=next++;
    try {
      return await new Promise<Snapshot>((resolve,reject)=>{
        pending.set(id,frame=>frame.kind==="state"?resolve(frame.value):reject(new Error("Lock query failed")));
        send({kind:"query",id});
      });
    } finally { pending.delete(id); }
  }
  async request(name:string,options:Options|Callback,callback:Callback|undefined=undefined) {
    name=`${name}`;
    if(typeof options==="function" && callback===undefined) callback=options;
    if(typeof callback!=="function") throw Object.assign(new TypeError('The "callback" argument must be of type function'),{code:"ERR_INVALID_ARG_TYPE"});
    const opts:Options=typeof options==="function"?{}:options??{};
    const {mode="exclusive",signal}=opts;
    const steal=!!opts.steal,ifAvailable=!!opts.ifAvailable;
    if(mode!=="exclusive" && mode!=="shared") throw Object.assign(new TypeError(`mode '${mode}' is not a valid enum value of type LockMode.`),{code:"ERR_INVALID_ARG_VALUE"});
    if(signal!==undefined) {
      if(!signal || typeof signal.addEventListener!=="function" || typeof signal.aborted!=="boolean") {
        throw Object.assign(new TypeError("Invalid options.signal"),{code:"ERR_INVALID_ARG_TYPE"});
      }
      if(signal.aborted) throw signal.reason;
    }
    if(name.startsWith("-")) unsupported("Lock name may not start with hyphen");
    if(steal && ifAvailable) unsupported("ifAvailable and steal are mutually exclusive");
    if(steal && mode==="shared") unsupported('mode: "shared" and steal are mutually exclusive');
    if(signal && (steal || ifAvailable)) unsupported("signal cannot be used with steal or ifAvailable");
    const id=next++;
    const info={name,mode,ifAvailable,steal};
    let failure:unknown;
    let stopListening: (() => void) | undefined;
    let admitted=false, release=true;
    let observing=true, cancelled=false;
    let withdrawn=false;
    let receivedGrant=false;
    let stolen=false;
    publish("start",{name,mode});
    const run=async (rejectRequest?:(reason:unknown)=>void)=>{
    try {
      // Resume the callback in the requesting Promise's async context.
      let revoke!:(error:unknown)=>void;
      const revoked=new Promise<never>((_,reject)=>{revoke=reject;});
      let abort:(()=>void)|undefined;
      const granted=new Promise<boolean>((resolve,reject)=>{
        if (signal) {
          abort = () => {
            if (!observing || cancelled) return;
            cancelled=true;
            if(!receivedGrant) {
              withdrawn=true;
              resolve(false);
            }
            let reason:unknown;
            try { reason=signal.reason || new DomError("The operation was aborted","AbortError"); }
            catch (error) { reason=error; }
            rejectRequest?.(reason);
          };
          // A synchronous locks.request.start subscriber may have cancelled
          // the request before its listener was attached.
          stopListening = watchAbort(signal, abort);
          if (signal.aborted) abort();
          if (cancelled) return;
        }
        pending.set(id,frame=>{
          // Local replies arrive inside the hub's queue mutation. Never
          // invoke an overridable signal remover from that synchronous path.
          if(frame.kind!=="grant") observing=false;
          switch(frame.kind) {
            case "grant": receivedGrant=true;withdrawn=false;resolve(true);break;
            case "miss": release=false;resolve(false);break;
            case "stolen": stolen=true;release=false;revoke(new DomError("Lock was stolen","AbortError"));break;
            case "overflow": release=false;reject(new DomError("Lock capacity exceeded","QuotaExceededError"));break;
          }
        });
        send({kind:"request",id,...info});
        admitted=true;
      });
      return await Promise.race([revoked,granted.then(held=>{
        if(held && stolen) return revoked;
        if(!cancelled && signal?.aborted) abort?.();
        observing=false;
        if(cancelled) return undefined;
        if(stolen) return revoked;
        publish(held?"grant":"miss",held?{name,mode}:{name,mode,ifAvailable});
        if(held && stolen) return revoked;
        return callback(held?new Lock(secret,name,mode):null);
      })]);
    } catch(error) { failure=error;throw error; }
    finally {
      observing=false;
      pending.delete(id);
      try {
        if(admitted && release) send({kind:withdrawn?"withdraw":"release",id});
      } finally {
        try { stopListening?.(); }
        finally { publish("end",{...info,error:failure}); }
      }
    }
    };
    if(!signal) return run();
    return new Promise<unknown>((resolve,reject)=>{
      run(reject).then(resolve,reject);
    });
  }
  get [Symbol.toStringTag]() { return "LockManager"; }
}
export const locks=new LockManager(secret);

// The browser application has one owner. Reuse the same queue, cancellation
// and release rules as native workers, without a cross-application relay.
export function localLocks() {
  const hub = new LockHub((_owner, reply) => {
    lockResult(reply);
    return true;
  });
  connectLocks(frame => hub.accept(0, frame));
  return locks;
}
