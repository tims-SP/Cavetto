// Spec: docs/specs/node-compat.md
import {EventTarget,receivedMessage,setMessageHandler,type MessageEvent} from "./message-events.ts";
import {DomError} from "./dom-exception.ts";
import {checkGraph} from "./clone-policy.ts";
import {encodeMessage} from "./thread-message.ts";
import {inspect} from "node:util";

type Handler=((e:MessageEvent)=>void)|null;
type ChannelState={name:string;id:number;active:boolean;ref:boolean;inbox:{message:unknown}[];message:Handler;messageerror:Handler};
const states=new WeakMap<BroadcastChannel,ChannelState>();
const channels=new Map<number,BroadcastChannel>();
let next=1;
let references=0;
let updateReference:((active:boolean)=>void)|undefined;
export function trackBroadcasts(update:(active:boolean)=>void) { updateReference=update; }
function reference(s:ChannelState,ref:boolean) {
  if (!s.active || s.ref===ref) return;
  s.ref=ref;
  references+=ref?1:-1;
  if (references===(ref?1:0)) updateReference?.(ref);
}
let scheduled=false;
export type BroadcastRequest={kind:"join";name:string;id:number}|{kind:"leave";id:number}|{kind:"broadcast";name:string;value:unknown};
// Delivery to other local channel instances never needs a thread transport.
type Relay = (frame:BroadcastRequest)=>void;
let send: Relay | undefined;
export function connectBroadcast(route:Relay) { send=route; }
export function activeBroadcasts() {
  return references>0;
}
function state(channel:BroadcastChannel) {
  const result=states.get(channel);
  if(!result) throw Object.assign(new TypeError("Expected a BroadcastChannel"),{code:"ERR_INVALID_THIS"});
  return result;
}
function clone(value:unknown) {
  checkGraph(value);
  if(typeof value==="symbol" || typeof value==="function") throw new DomError(String(value)+" could not be cloned.","DataCloneError");
  if ((typeof MessageChannel==="function" && value instanceof MessageChannel) ||
      (typeof MessagePort==="function" && value instanceof MessagePort)) {
    throw new DomError("Object that needs transfer was found in message but not listed in transferList","DataCloneError");
  }
  if(typeof structuredClone==="function") return structuredClone(value);
  return JSON.parse(encodeMessage(value)) as unknown;
}
function schedule() {
  if (scheduled) return;
  scheduled=true;
  const drain=()=>{
    scheduled=false;
    for (const channel of [...channels.values()]) {
      const s=state(channel);
      const batch=s.inbox.slice(0,256);
      if (s.inbox.length>batch.length) schedule();
      for(const item of batch) {
        if(!s.active) break;
        if(s.inbox[0]!==item) continue;
        s.inbox.shift();
        channel.dispatchEvent(receivedMessage("message",item.message));
      }
    }
  };
  if(typeof setImmediate==="function") setImmediate(drain);
  else void Promise.resolve().then(drain);
}
export function enqueueBroadcast(id:number,message:unknown) {
  const channel=channels.get(id);
  if (!channel) return;
  const s=state(channel);
  if (s.inbox.length>=4096) throw Object.assign(new Error("Channel inbox full"),{code:"ENOBUFS"});
  s.inbox.push({message});
  schedule();
}
// A closed BroadcastChannel has already dropped its MessagePort handle.
export function isOpenBroadcastChannel(value:unknown):value is BroadcastChannel {
  return states.get(value as BroadcastChannel)?.active === true;
}
export function receiveBroadcast(channel:BroadcastChannel) { return state(channel).inbox.shift(); }
// Property handlers keep their position when reassigned and do not consume
// an independent addEventListener registration of the same callback.
function dispatchHandler(this:BroadcastChannel,event:MessageEvent) {
  const type = event.type === "message" ? "message" : "messageerror";
  return state(this)[type]?.call(this,event);
}
function setHandler(channel:BroadcastChannel,type:"message"|"messageerror",fn:Handler) {
  const s=state(channel);
  s[type]=typeof fn==="function" ? fn : null;
  setMessageHandler(channel,type,dispatchHandler,!!s[type]);
}
export class BroadcastChannel extends EventTarget {
  constructor(name:string) {
    super();
    if (!arguments.length) throw Object.assign(new TypeError('The "name" argument must be specified'),{code:"ERR_MISSING_ARGS"});
    if(typeof name==="symbol") throw new TypeError("Cannot convert a Symbol value to a string");
    if(channels.size>=4096) throw Object.assign(new Error("Channel limit reached"),{code:"ENOBUFS"});
    name=`${name}`;
    if(channels.size>=4096) throw Object.assign(new Error("Channel limit reached"),{code:"ENOBUFS"});
    const id=next++;
    send?.({kind:"join",id,name});
    states.set(this,{id,name,active:true,ref:false,inbox:[],message:null,messageerror:null});
    channels.set(id,this);
    reference(state(this),true);
  }
  get name() { return state(this).name; }
  get onmessage() { return state(this).message; }
  set onmessage(fn:Handler) { setHandler(this,"message",fn); }
  get onmessageerror() { return state(this).messageerror; }
  set onmessageerror(fn:Handler) { setHandler(this,"messageerror",fn); }
  ref() { reference(state(this),true);return this; }
  unref() { reference(state(this),false);return this; }
  close() {
    const s=state(this);
    if (!s.active) return;
    send?.({kind:"leave",id:s.id});
    reference(s,false);
    s.active=false;
    s.inbox.length=0;
    channels.delete(s.id);
  }
  postMessage(value:unknown) {
    const s=state(this);
    if(!arguments.length) throw Object.assign(new TypeError('The "message" argument must be specified'),{code:"ERR_MISSING_ARGS"});
    if(!s.active) throw new DomError("BroadcastChannel is closed.","InvalidStateError");
    const copied=clone(value);
    if(!s.active) throw new DomError("Message could not be posted.","Error");
    send?.({kind:"broadcast",name:s.name,value:copied});
    for (const [id,channel] of channels) {
      if (channel!==this && state(channel).name===s.name) enqueueBroadcast(id,clone(copied));
    }
  }
  [Symbol.for("nodejs.util.inspect.custom")](depth:number) {
    const {name,active}=state(this);
    return depth<0 ? "BroadcastChannel" : `BroadcastChannel { name: ${inspect(name)}, active: ${active} }`;
  }
  get [Symbol.toStringTag]() { return "BroadcastChannel"; }
}
for (const key of ["name","close","postMessage","onmessage","onmessageerror"]) {
  Object.defineProperty(BroadcastChannel.prototype,key,{enumerable:true});
}
