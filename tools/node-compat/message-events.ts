// Spec: docs/specs/node-compat.md
import {checkTargetLimit, setTargetLimit} from "./event-target-limits.ts";
import {received} from "./argument-errors.ts";
import {resistantOption, type ResistantOptions} from "./abort.ts";
import {watchAbort} from "./event-abort-listener.ts";
import {DomError} from "./dom-exception.ts";

// Message admission and transfers can finish before the wake is requested.
// When every timer slot is occupied, deliver the admitted work once at the
// next checkpoint. Never spin attempting to allocate the same immediate.
export function scheduleMessage(task:()=>void, schedule=globalThis.setImmediate) {
  if (typeof schedule==="function") {
    try { return schedule(task); }
    catch (error) {
      if ((error as NodeJS.ErrnoException)?.code!=="ENOBUFS") throw error;
    }
  }
  process.nextTick(task);
  return undefined;
}

function required(name:string):never {
  throw new TypeError(name+" constructor: 1 argument required, but 0 found.");
}
type Init = {bubbles?:boolean; cancelable?:boolean; composed?:boolean};
type State = {target:unknown; current:unknown; cancelled:boolean; stopped:boolean; passive:boolean};
const states = new WeakMap<Event,State>();
function eventState(target:Event):State {
  const state=states.get(target);
  if (!state) throw Object.assign(new TypeError('Value of "this" must be of type Event'),{code:"ERR_INVALID_THIS"});
  return state;
}
export class Event {
  get type() { eventState(this); return this.#type; }
  #type:string;
  get bubbles() { eventState(this); return this.#bubbles; }
  #bubbles:boolean;
  get cancelable() { eventState(this); return this.#cancelable; }
  #cancelable:boolean;
  get composed() { eventState(this); return this.#composed; }
  #composed:boolean;
  get isTrusted() { return false; }
  get timeStamp() { eventState(this); return this.#timeStamp; }
  readonly #timeStamp=globalThis.performance?.now() ?? Date.now();
  constructor(type:string,opts:Init={}) {
    if (!arguments.length) {
      throw Object.assign(new TypeError('The "type" argument must be specified'),{code:"ERR_MISSING_ARGS"});
    }
    options(arguments[1]);
    this.#type=`${type}`;
    this.#bubbles=!!opts?.bubbles;
    this.#cancelable=!!opts?.cancelable;
    this.#composed=!!opts?.composed;
    states.set(this,{target:null,current:null,cancelled:false,stopped:false,passive:false});
  }
  get target() { return eventState(this).target; }
  get currentTarget() { return eventState(this).current; }
  get srcElement() { return eventState(this).target; }
  get eventPhase() { return eventState(this).current ? 2 : 0; }
  get defaultPrevented() { return eventState(this).cancelled; }
  composedPath() { const state=eventState(this); return state.current ? [state.current] : []; }
  preventDefault() {
    const state=eventState(this);
    if (this.#cancelable && !state.passive) state.cancelled=true;
  }
  #stopped=false;
  get cancelBubble() { eventState(this); return this.#stopped; }
  set cancelBubble(value:boolean) { eventState(this); if(value) this.#stopped=true; }
  get returnValue() { return !eventState(this).cancelled; }
  set returnValue(value:boolean) {
    const state=eventState(this);
    if (!value && this.#cancelable && !state.passive) state.cancelled=true;
  }
  initEvent(type:string,bubbles=false,cancelable=false) {
    if (!arguments.length) {
      throw Object.assign(new TypeError('The "type" argument must be specified'),{code:"ERR_MISSING_ARGS"});
    }
    const state=eventState(this);
    if(state.current) return;
    this.#type=`${type}`;
    this.#bubbles=!!bubbles;
    this.#cancelable=!!cancelable;
    this.#composed=false;
    this.#stopped=false;
    state.current=null;
    state.target=null;
    state.cancelled=false;
    state.stopped=false;
  }
  stopPropagation() { eventState(this); this.cancelBubble=true; }
  stopImmediatePropagation() { const state=eventState(this); this.stopPropagation(); state.stopped=true; }
  [Symbol.for("nodejs.util.inspect.custom")](depth:number,options:{depth?:number|null},inspect:typeof import("node:util").inspect) {
    const state=eventState(this);
    const name=this.constructor.name;
    if(depth<0) return name;
    if(depth===0) return name+" [Object]";
    const opts={...options};
    if(typeof opts.depth==="number") opts.depth--;
    return name+" "+inspect({type:this.#type,defaultPrevented:state.cancelled,cancelable:this.#cancelable,timeStamp:this.#timeStamp},opts);
  }
  get [Symbol.toStringTag]() { return "Event"; }
}

for(const [key,value] of Object.entries({NONE:0,CAPTURING_PHASE:1,AT_TARGET:2,BUBBLING_PHASE:3})) {
  for(const target of [Event,Event.prototype]) Object.defineProperty(target,key,{value,enumerable:true});
}

function options(value:unknown):void {
  if (value===null || value===undefined) return;
  if (typeof value!=="object") {
    const detail=received(value);
    throw Object.assign(new TypeError(`The "options" argument must be of type object. Received ${detail}`),{code:"ERR_INVALID_ARG_TYPE"});
  }
}
type CustomInit = Init & {detail?:unknown};
const details = new WeakMap<Event,unknown>();
export class CustomEvent extends Event {
  get detail() {
    if (!details.has(this)) {
      throw Object.assign(new TypeError('Value of "this" must be of type CustomEvent'),{code:"ERR_INVALID_THIS"});
    }
    return details.get(this);
  }
  constructor(type:string,opts:CustomInit|null={}) {
    if (!arguments.length) {
      throw Object.assign(new TypeError('The "type" argument must be specified'),{code:"ERR_MISSING_ARGS"});
    }
    options(arguments[1]);
    super(type,opts??{});
    details.set(this,opts?.detail??null);
  }
  override get [Symbol.toStringTag]() { return "CustomEvent"; }
}

function port(value:unknown,field:string) {
  if (typeof MessagePort!=="function" || !(value instanceof MessagePort)) {
    throw new TypeError(`MessageEvent constructor: Expected eventInitDict.${field} ("${JSON.stringify(value)}") to be an instance of MessagePort.`);
  }
  return value;
}
type MessageInit = Init & {data?:unknown;origin?:string;lastEventId?:string;source?:MessagePort|null;ports?:Iterable<MessagePort>};
// Delivery already validated the transferred endpoints. Do not consult a
// mutable global constructor or turn a received undefined into the public
// constructor's default null.
export let receivedMessage:(type:string,data:unknown,ports?:readonly MessagePort[])=>MessageEvent;
export class MessageEvent extends Event {
  static {
    receivedMessage = (type,data,ports) => {
      const event = new MessageEvent(type,Object.create(null));
      event.#data = data;
      if (ports?.length) event.#ports = Object.freeze(ports.slice());
      return event;
    };
  }
  get data() { return this.#data; }
  #data:unknown;
  get origin() { return this.#origin; }
  readonly #origin:string;
  get lastEventId() { return this.#lastEventId; }
  readonly #lastEventId:string;
  get source() { return this.#source; }
  readonly #source:MessagePort|null;
  get ports() { return this.#ports; }
  #ports:readonly MessagePort[];
  constructor(type:string,opts:MessageInit={}) {
    if (!arguments.length) required("MessageEvent");
    super(type,opts);
    const {data=null,origin="",lastEventId="",source=null,ports=[]}=opts??{};
    this.#data=data;
    this.#origin=`${origin}`;
    this.#lastEventId=`${lastEventId}`;
    this.#source=source===null ? null : port(source,"source");
    if (typeof ports?.[Symbol.iterator]!=="function") {
      throw new TypeError(`MessageEvent constructor: eventInitDict.ports (${ports}) is not iterable.`);
    }
    this.#ports=Object.freeze(Array.from(ports,(p,i)=>port(p,"ports["+i+"]")));
  }
  initMessageEvent(type:string,bubbles=false,cancelable=false,data:unknown=null,origin="",lastEventId="",source:MessagePort|null=null,ports:MessagePort[]=[]) {
    return new MessageEvent(type,{bubbles,cancelable,data,origin,lastEventId,source,ports});
  }
  override get [Symbol.toStringTag]() { return "MessageEvent"; }
}
export class CloseEvent extends Event {
  get wasClean() { return this.#wasClean; }
  readonly #wasClean:boolean;
  get code() { return this.#code; }
  readonly #code:number;
  get reason() { return this.#reason; }
  readonly #reason:string;
  constructor(type:string,opts:Init & {code?:number;wasClean?:boolean;reason?:string}={}) {
    if (!arguments.length) required("CloseEvent");
    super(type,opts);
    this.#wasClean=!!opts?.wasClean;
    this.#code=+(opts?.code??0)&65535;
    this.#reason=opts?.reason===undefined ? "" : `${opts.reason}`;
  }
  override get [Symbol.toStringTag]() { return "CloseEvent"; }
}

type Listener = ((e:MessageEvent)=>void)|{handleEvent(e:MessageEvent):void};
export let eventTargetSnapshots: (target: unknown, type: string | symbol) => Listener[] | undefined;
type ListenerChange = (type:string,active:boolean)=>void;
type Delivery = "value" | "event" | undefined;
export let setMessageHandler:(target:EventTarget,type:string,wrapper:Listener,active:boolean)=>void;
// Node and DOM listeners on a MessagePort share registration order, removal,
// abort, once and propagation. Only the argument delivered to them differs.
export let bindPortEvents:(target:EventTarget,change:ListenerChange)=>{
  add(type:string,listener:Listener,once:boolean):void;
  emit(event:Event,value:unknown):Delivery;
  count(type:string):number;
  names():string[];
  clear(type?:string):void;
};
type Registration = {
  once:boolean;capture:boolean;passive:boolean;resistant:boolean;node:boolean;
  previous?:Registration|undefined;
  next?:Registration|undefined;
} & (
  {listener:Listener;owner?:undefined} | {listener:WeakRef<Listener>;owner:WeakRef<object>}
);
// Each event has at most one property handler. A null assignment keeps
// its original position without keeping the target referenced or counting
// towards warnings, listener snapshots or the active listener count.
class ListenerList extends Set<Registration> {
  inactive:Registration|undefined;
  #last:Registration|undefined;
  get active() { return this.size - (this.inactive ? 1 : 0); }

  // The Set retains membership and snapshot order. Link registrations for
  // dispatch so an in-flight cursor still knows a removed listener's successor.
  override add(entry:Registration):this {
    if (this.has(entry)) return this;
    entry.previous=this.#last;
    entry.next=undefined;
    if (this.#last) this.#last.next=entry;
    this.#last=entry;
    return super.add(entry);
  }
  override delete(entry:Registration):boolean {
    if (!super.delete(entry)) return false;
    if (entry.previous) entry.previous.next=entry.next;
    if (entry.next) entry.next.previous=entry.previous;
    else this.#last=entry.previous;
    entry.previous=undefined;
    return true;
  }
}
const keepAlive=new WeakMap<object,WeakMap<Registration,Listener>>();
const weakHandler=Symbol.for("cavetto.events.weakHandler");
function live(r:Registration):Listener|undefined { return r.owner ? r.listener.deref() : r.listener; }
// Retain only while both the resource and this specific registration live.
let prune:(target:EventTarget,type:string)=>void;
const deadRegistry = new FinalizationRegistry<{ref:WeakRef<EventTarget>;type:string}>(({ref,type})=>{
  const target = ref.deref();
  if (target) prune(target,type);
});
// Each signal option registers its own one-shot hook, even on duplicate
// adds. A removed listener can be added again before the signal aborts.
// Keep neither endpoint alive while the signal is pending.
type AbortHook = {signal:WeakRef<AbortSignal>;handler:WeakRef<()=>void>};
const abortHooks = new FinalizationRegistry<AbortHook>(({signal,handler})=>{
  const remove=handler.deref();
  if(!remove) return;
  abortHooks.unregister(remove);
  signal.deref()?.removeEventListener("abort",remove);
});
function onAbort(target:WeakRef<EventTarget>, type:string, callback:WeakRef<Listener>, capture:boolean, signal:AbortSignal) {
  // A custom addEventListener can abort or re-enter before this add
  // commits. It must not remove a separately registered listener.
  let armed=false, fired=false;
  const handler = () => {
    if (fired) return;
    fired=true;
    if (!armed) return;
    abortHooks.unregister(handler);
    const t = target.deref();
    const listener = callback.deref();
    if (t && listener) t.removeEventListener(type, listener, capture);
  };
  const remove = watchAbort(signal, handler);
  try {
    if (!signal.aborted && !fired) {
      const held = {signal:new WeakRef(signal),handler:new WeakRef(handler)};
      abortHooks.register(target.deref()!, held, handler);
      abortHooks.register(callback.deref()!, held, handler);
      armed=true;
      return true;
    }
  } catch (error) {
    abortHooks.unregister(handler);
    try { remove(); } catch { /* Preserve the registration error. */ }
    throw error;
  }
  remove();
  return false;
}
// EventTarget reports listener failures after dispatch, including errors
// thrown while reading or invoking a user-supplied thenable.
function reportFailure(error:unknown) {
  process.nextTick(() => { throw error; });
}
function observeResult(value:unknown) {
  const then = (value as {then?:unknown}|null|undefined)?.then;
  if (typeof then === "function") Reflect.apply(then,value,[undefined,reportFailure]);
}
export class EventTarget {
  constructor() { setTargetLimit(this); }
  static {
    setMessageHandler = (target,type,wrapper,active) => target.#add(type,wrapper,false,false,active);
    bindPortEvents = (target,change) => {
      target.#change = change;
      return {
        add:(type,listener,once) => target.#add(type,listener,{once},true),
        emit:(event,value) => target.#dispatch(event,value),
        names:() => [...target.#listeners.keys()].filter(type => target.#listeners.get(type)!.active),
        count:type => target.#listeners.get(type)?.active ?? 0,
        clear:type => {
          for (const [name,list] of target.#listeners) {
            if (type!==undefined && name!==type) continue;
            for (const entry of list) {
              const listener = live(entry);
              if (listener) target.removeEventListener(name,listener,entry.capture);
            }
          }
        },
      };
    };
    prune = (target,type) => {
      const list = target.#listeners.get(type);
      if (!list) return;
      const before = list.active;
      for (const entry of list) if (!live(entry)) list.delete(entry);
      target.#changed(type,list,before);
    };
    eventTargetSnapshots = (target, type) => {
      if (!(target instanceof EventTarget)) return;
      if (typeof type !== "string") return [];
      const list = target.#listeners.get(type);
      const result: Listener[] = [];
      if (list) for(const entry of list) {
        if (entry === list.inactive) continue;
        const callback = live(entry);
        if(callback) result.push(callback);
      }
      return result;
    };
  }
  #listeners=new Map<string,ListenerList>();
  #change?:ListenerChange;
  #changed(type:string,list:ListenerList,before:number) {
    if (!list.size) this.#listeners.delete(type);
    const count = list.active;
    if (!!before !== !!count) this.#change?.(type,count>0);
    if (count>before) checkTargetLimit(this,type,count);
  }
  static #checkThis(value:unknown):void {
    if (typeof value!=="object" || value===null || !(#listeners in (value))) {
      throw Object.assign(new TypeError('Value of "this" must be of type EventTarget'),{code:"ERR_INVALID_THIS"});
    }
  }
  static #checkListener(value:unknown):void {
    if (value!=null && typeof value!=="function" && typeof value!=="object") {
      throw Object.assign(new TypeError(`The "listener" argument must be an instance of EventListener. Received ${received(value)}`),{code:"ERR_INVALID_ARG_TYPE"});
    }
  }
  addEventListener(type:string,listener:Listener|null,opts:ResistantOptions|boolean={}) {
    EventTarget.#checkThis(this);
    this.#add(type,listener,opts,false);
  }
  #add(type:string,listener:Listener|null,opts:ResistantOptions|boolean,node:boolean,propertyActive?:boolean) {
    if(typeof opts!=="boolean" && typeof opts!=="function") options(opts);
    const once=typeof opts!=="boolean" && !!opts?.once;
    const capture=typeof opts==="boolean"?opts:!!opts?.capture;
    const passive=typeof opts!=="boolean" && !!opts?.passive;
    const signal=typeof opts!=="boolean" ? opts?.signal : undefined;
    const resource=typeof opts==="boolean" ? undefined : (opts as { [weakHandler]?: object } | null | undefined)?.[weakHandler];
    const resistant = typeof opts !== "boolean" && !!opts?.[resistantOption];
    if (signal!==undefined) {
      if (typeof signal!=="object" || signal===null || !("aborted" in signal)) {
        throw Object.assign(new TypeError('The "options.signal" property must be an instance of AbortSignal. Received '+received(signal)),{code:"ERR_INVALID_ARG_TYPE"});
      }
      if (signal.aborted) return;
    }
    EventTarget.#checkListener(listener);
    if (!listener) return;
    type=`${type}`;
    const owner=resource && new WeakRef(resource);
    if (signal && !onAbort(new WeakRef(this),type,new WeakRef(listener),capture,signal)) return;
    const list=this.#listeners.get(type)??new ListenerList();
    const before = list.active;
    for (const entry of list) if (live(entry)===listener && entry.capture===capture) {
      if (propertyActive!==undefined) {
        list.inactive = propertyActive ? undefined : entry;
        this.#changed(type,list,before);
      }
      return;
    }
    const entry:Registration = owner
      ? {listener:new WeakRef(listener),capture,once,passive,resistant,node,owner}
      : {listener,capture,once,passive,resistant,node};
    if (resource) {
      let map=keepAlive.get(resource);
      if(!map) { map=new WeakMap(); keepAlive.set(resource,map); }
      map.set(entry,listener);
      deadRegistry.register(listener,{ref:new WeakRef(this),type},entry);
    }
    list.add(entry);
    this.#listeners.set(type,list);
    if (propertyActive===false) list.inactive = entry;
    this.#changed(type,list,before);
  }
  removeEventListener(type:string,listener:Listener|null,opts:EventListenerOptions|boolean={}) {
    EventTarget.#checkThis(this);
    EventTarget.#checkListener(listener);
    type=`${type}`;
    const capture=typeof opts==="boolean"?opts:!!opts?.capture;
    const list=this.#listeners.get(type);
    if (!list) return;
    const before = list.active;
    for(const r of list) if(live(r)===listener && r.capture===capture) {
      if(r.owner) {
        deadRegistry.unregister(r);
        const owner=r.owner.deref();
        if(owner) keepAlive.get(owner)?.delete(r);
      }
      list.delete(r);
      if (list.inactive === r) list.inactive = undefined;
    }
    this.#changed(type,list,before);
  }
  dispatchEvent(event:Event) {
    EventTarget.#checkThis(this);
    this.#dispatch(event,event);
    return !eventState(event).cancelled;
  }
  #dispatch(event:Event,nodeValue:unknown):Delivery {
    let delivered:Delivery;
    const state=states.get(event);
    if (!state) throw Object.assign(new TypeError('The "event" argument must be an instance of Event. Received '+received(event)),{code:"ERR_INVALID_ARG_TYPE"});
    if (state.current) throw new DomError("Already dispatching","InvalidStateError");
    state.current=state.target=this;
    try {
      const type = event.type;
      const list=this.#listeners.get(type);
      if (!list) return;
      // Cache exactly one successor before invoking a listener. An append
      // at the tail is visible only if a later listener reaches that tail.
      let next:Registration|undefined=list.values().next().value;
      while (next) {
        const r:Registration=next;
        next=r.next;
        if (state.stopped && !r.resistant) continue;
        if (!list.has(r) || list.inactive===r) continue;
        const callback=live(r);
        if(!callback)continue;
        if (r.once) this.removeEventListener(type,callback,r.capture);
        const value = (r.node ? nodeValue : event) as MessageEvent;
        state.passive = r.passive && !r.node;
        try {
          if (typeof callback !== "function" && !callback.handleEvent) continue;
          const method = typeof callback === "function" ? callback : callback.handleEvent;
          // A preceding listener can remove or stop the only DOM recipient.
          // Once a callback sees the event, it may retain all of its ports.
          if (typeof method === "function") {
            if (!r.node) delivered = "event";
            else delivered ??= "value";
          }
          observeResult(Reflect.apply(method,typeof callback === "function" ? this : callback,[value]));
        } catch (error) {
          reportFailure(error);
        } finally {
          state.passive = false;
        }
      }
    } finally { state.current=null;state.stopped=false; }
    return delivered;
  }
}

for(const [name,ctor] of Object.entries({Event,EventTarget,MessageEvent,CloseEvent,CustomEvent})) {
  Object.defineProperty(ctor,"name",{value:name,configurable:true});
  for(const key of Object.getOwnPropertyNames(ctor.prototype)) {
    if (key!=="constructor" && Object.getOwnPropertyDescriptor(ctor.prototype,key)?.configurable) Object.defineProperty(ctor.prototype,key,{enumerable:true,configurable:key!=="isTrusted"});
  }
}
