// Spec: docs/specs/node-compat.md
import {DomError} from "./dom-exception.ts";

function required(name:string):never {
  throw new TypeError(name+" constructor: 1 argument required, but 0 found.");
}
type Init = {bubbles?:boolean; cancelable?:boolean; composed?:boolean};
type State = {target:unknown; current:unknown; cancelled:boolean; stopped:boolean};
const states = new WeakMap<Event,State>();
export class Event {
  readonly type:string;
  readonly bubbles:boolean;
  readonly cancelable:boolean;
  readonly composed:boolean;
  readonly isTrusted=false;
  readonly timeStamp=globalThis.performance?.now() ?? Date.now();
  constructor(type:string,opts:Init={}) {
    if (!arguments.length) required("Event");
    this.type=`${type}`;
    this.bubbles=!!opts?.bubbles;
    this.cancelable=!!opts?.cancelable;
    this.composed=!!opts?.composed;
    states.set(this,{target:null,current:null,cancelled:false,stopped:false});
  }
  get target() { return states.get(this)?.target; }
  get currentTarget() { return states.get(this)?.current; }
  get srcElement() { return this.target; }
  get eventPhase() { return this.currentTarget ? 2 : 0; }
  get defaultPrevented() { return states.get(this)?.cancelled; }
  composedPath() { return this.currentTarget ? [this.currentTarget] : []; }
  preventDefault() { if (this.cancelable) states.get(this)!.cancelled=true; }
  cancelBubble=false;
  stopPropagation() { this.cancelBubble=true; }
  stopImmediatePropagation() { this.stopPropagation();states.get(this)!.stopped=true; }
  get [Symbol.toStringTag]() { return "Event"; }
}

for(const [key,value] of Object.entries({NONE:0,CAPTURING_PHASE:1,AT_TARGET:2,BUBBLING_PHASE:3})) {
  for(const target of [Event,Event.prototype]) Object.defineProperty(target,key,{value,enumerable:true});
}

function port(value:unknown,field:string) {
  if (typeof MessagePort!=="function" || !(value instanceof MessagePort)) {
    throw new TypeError(`MessageEvent constructor: Expected eventInitDict.${field} ("${JSON.stringify(value)}") to be an instance of MessagePort.`);
  }
  return value;
}
type MessageInit = Init & {data?:unknown;origin?:string;lastEventId?:string;source?:MessagePort|null;ports?:Iterable<MessagePort>};
export class MessageEvent extends Event {
  readonly data:unknown;
  readonly origin:string;
  readonly lastEventId:string;
  readonly source:MessagePort|null;
  readonly ports:readonly MessagePort[];
  constructor(type:string,opts:MessageInit={}) {
    if (!arguments.length) required("MessageEvent");
    super(type,opts);
    const {data=null,origin="",lastEventId="",source=null,ports=[]}=opts??{};
    this.data=data;
    this.origin=`${origin}`;
    this.lastEventId=`${lastEventId}`;
    this.source=source===null ? null : port(source,"source");
    if (typeof ports?.[Symbol.iterator]!=="function") {
      throw new TypeError(`MessageEvent constructor: eventInitDict.ports (${ports}) is not iterable.`);
    }
    this.ports=Object.freeze(Array.from(ports,(p,i)=>port(p,"ports["+i+"]")));
  }
  initMessageEvent(type:string,bubbles=false,cancelable=false,data:unknown=null,origin="",lastEventId="",source:MessagePort|null=null,ports:MessagePort[]=[]) {
    return new MessageEvent(type,{bubbles,cancelable,data,origin,lastEventId,source,ports});
  }
  override get [Symbol.toStringTag]() { return "MessageEvent"; }
}
export class CloseEvent extends Event {
  readonly wasClean:boolean;
  readonly code:number;
  readonly reason:string;
  constructor(type:string,opts:Init & {code?:number;wasClean?:boolean;reason?:string}={}) {
    if (!arguments.length) required("CloseEvent");
    super(type,opts);
    this.wasClean=!!opts?.wasClean;
    this.code=+(opts?.code??0)&65535;
    this.reason=opts?.reason===undefined ? "" : `${opts.reason}`;
  }
  override get [Symbol.toStringTag]() { return "CloseEvent"; }
}

type Listener = ((e:MessageEvent)=>void)|{handleEvent(e:MessageEvent):void};
type Registration = {listener:Listener;once:boolean;capture:boolean;detach?:()=>void};
export class EventTarget {
  #listeners=new Map<string,Set<Registration>>();
  addEventListener(type:string,listener:Listener|null,opts:AddEventListenerOptions|boolean={}) {
    if (!listener) return;
    const {capture=false,once=false,signal}=typeof opts==="boolean"?{capture:opts}:opts??{};
    if (signal?.aborted) return;
    const list=this.#listeners.get(type)??new Set<Registration>();
    for(const r of list) if(r.listener===listener && r.capture===capture)return;
    const entry:Registration={listener,capture,once};
    if (signal) {
      const remove=()=>this.removeEventListener(type,listener,capture);
      signal.addEventListener("abort",remove,{once:true});
      entry.detach=()=>signal.removeEventListener("abort",remove);
    }
    list.add(entry);
    this.#listeners.set(type,list);
  }
  removeEventListener(type:string,listener:Listener|null,opts:EventListenerOptions|boolean={}) {
    const capture=typeof opts==="boolean"?opts:!!opts?.capture;
    const list=this.#listeners.get(type);
    if (!list) return;
    for(const r of list) if(r.listener===listener && r.capture===capture) {
      r.detach?.();
      list.delete(r);
    }
    if (!list.size) this.#listeners.delete(type);
  }
  dispatchEvent(event:Event) {
    const state=states.get(event);
    if (!state) throw Object.assign(new TypeError("Expected an Event"),{code:"ERR_INVALID_ARG_TYPE"});
    if (state.current) throw new DomError("Already dispatching","InvalidStateError");
    state.current=state.target=this;
    const list=this.#listeners.get(event.type);
    try {
      for(const r of [...list??[]]) {
        if (state.stopped) break;
        if (!list?.has(r)) continue;
        if (r.once) this.removeEventListener(event.type,r.listener,r.capture);
        if(typeof r.listener==="function") r.listener.call(this,event as MessageEvent);
        else r.listener.handleEvent(event as MessageEvent);
      }
    } finally { state.current=null;state.stopped=false; }
    return !state.cancelled;
  }
}
