// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";
import {cloneForPort,registerPortCodec} from "./blob-storage.ts";
import {DomError} from "./dom-exception.ts";
import {setTargetLimit,targetLimit} from "./event-target-limits.ts";
import {validateMaxListeners} from "./listener-limit.ts";
import {type BroadcastChannel,isOpenBroadcastChannel,receiveBroadcast} from "./broadcast.ts";
import {
  bindPortEvents,CustomEvent,Event,EventTarget,receivedMessage,setMessageHandler,type MessageEvent,
} from "./message-events.ts";
import {transferItems,type WorkerTransfer} from "./thread-message.ts";

const token = Symbol("MessageChannel");
const setHas = Set.prototype.has, append = Array.prototype.push;
export type PortDelivery = {message:unknown; ports:MessagePort[]; discard():void; releaseUnused():void};
type Entry = {message:unknown} & Partial<PortDelivery>;
let isPort:(item:unknown)=>item is MessagePort;
type Connection = {
  postMessage(value:unknown,transfer:WorkerTransfer):void;
  close():void;
  receive?():Entry|undefined;
};
const connections = new WeakMap<MessagePort,Connection>();
export let emitTransferred:(target:MessagePort,entry:PortDelivery)=>void;
const peers = new WeakMap<MessagePort,MessagePort>();
const references = new Set<MessagePort>();
let schedulePort:(port:MessagePort)=>void;
export let portStarted:(port:MessagePort)=>boolean;
let updateReference:(()=>void)|undefined;
export function trackPorts(update:()=>void) { updateReference = update; }
export function portsBusy() { return references.size > 0; }
function unreference(port:MessagePort) {
  if (references.delete(port) && !references.size) updateReference?.();
}
export function connectPort(connection:Connection) {
  const port = new MessagePort(token);
  connections.set(port,connection);
  return port;
}
const queues = new WeakMap<MessagePort, Entry[]>();
const reservations = new WeakMap<Entry[], number>();
const pendingClose = new WeakSet<MessagePort>();
const closing = new WeakSet<MessagePort>();

function finishClose(port: MessagePort) {
  if (closing.has(port) || !queues.has(port)) return;
  closing.add(port);
  pendingClose.delete(port);
  unreference(port);
  const finish = () => {
    const discarded = queues.get(port);
    queues.delete(port);
    closing.delete(port);
    // An unavailable control channel must not strand later unread offers.
    if (discarded) for (const entry of discarded) discardPorts(entry,port);
    port.dispatchEvent(new Event("close"));
  };
  if (typeof setImmediate === "function") {
    try { setImmediate(finish); return; }
    catch (error) {
      if ((error as {code?:string})?.code !== "ENOBUFS") throw error;
    }
  }
  // Even when every timer slot is occupied, release the queue asynchronously.
  process.nextTick(finish);
}

function finishIfDrained(port: MessagePort) {
  if (pendingClose.has(port) && queues.get(port)?.length === 0) finishClose(port);
}

/** Local peers and the parent link share the same listener and reference state. */
class Port extends EventTarget {
  static {
    isPort = (item:unknown):item is Port => typeof item==="object" && item!==null && #events in item;
    schedulePort = port => port.#schedule();
    portStarted = port => port.#started;
    emitTransferred = (target,entry) => target.#emit("message",entry.message,entry);
  }
  readonly #events = bindPortEvents(this,(type,active) => {
    if (type !== "message") return;
    if (active) { this.ref(); this.#start(); }
    else { this.unref(); this.#started = false; }
  });
  #started = false;
  #scheduled = false;
  #handler: ((event:MessageEvent)=>void)|null=null;
  #errorHandler: ((event:MessageEvent)=>void)|null=null;
  constructor(secret: symbol, peer?: MessagePort) {
    super();
    if (secret !== token) throw invalidPort();
    queues.set(this, []);
    if (peer) {
      peers.set(this,peer);
      peers.set(peer,this);
    }
  }
  on(type:string,listener:(value:unknown)=>void) {
    this.#events.add(type,listener,false);
    return this;
  }
  addListener(type:string,listener:(value:unknown)=>void) { return this.on(type,listener); }
  once(type:string,listener:(value:unknown)=>void) {
    this.#events.add(type,listener,true);
    return this;
  }
  off(type:string,listener:(value:unknown)=>void,options?:EventListenerOptions|boolean) {
    this.removeEventListener(type,listener,options);
    return this;
  }
  removeListener(type:string,listener:(value:unknown)=>void,options?:EventListenerOptions|boolean) {
    return this.off(type,listener,options);
  }
  listenerCount(type:string) { return this.#events.count(String(type)); }
  eventNames() { return this.#events.names(); }
  getMaxListeners() { return targetLimit(this); }
  setMaxListeners(count:number) {
    validateMaxListeners(count);
    setTargetLimit(this,count);
  }
  removeAllListeners(type?:string) {
    this.#events.clear(type===undefined ? undefined : String(type));
    return this;
  }
  emit(type:string,data?:unknown) {
    if (typeof type !== "string") {
      throw Object.assign(new TypeError('The "type" argument must be of type string. Received '+received(type)),
        {code:"ERR_INVALID_ARG_TYPE"});
    }
    return this.#emit(type,data);
  }
  #emit(type:string,data:unknown,entry?:Entry) {
    if (!this.#events.count(type)) {
      // start() can drain the queue without an installed listener.
      if (entry) discardPorts(entry,this);
      return false;
    }
    const ports = entry?.ports ?? [];
    const event = type === "message" || type === "messageerror"
      ? receivedMessage(type,data,ports as unknown as globalThis.MessagePort[])
      : new CustomEvent(type,{detail:data});
    const delivered = this.#events.emit(event,data);
    if (entry && !delivered) discardPorts(entry,this);
    else if (entry && (delivered === "value" || !ports.length)) releaseUnused(entry,this);
    return true;
  }
  postMessage(message: unknown, transferList: WorkerTransfer = []) {
    if (!arguments.length) {
      throw Object.assign(new TypeError("Not enough arguments to MessagePort.postMessage"),{code:"ERR_MISSING_ARGS"});
    }
    const list = transferItems(transferList,this);
    const connection = connections.get(this);
    if (connection) {
      connection.postMessage(message,list);
      return connections.get(this) === connection;
    }
    const transfer = Array.from(list);
    const peer = peers.get(this);
    if (!peer) {
      // Detached ports still serialize. No recipient can own the new ends.
      discardPorts(localMessage(message,transfer));
      return pendingClose.has(this) ? false : undefined;
    }
    const queue = queues.get(peer);
    if (!queue) invalidTransfer();
    const reserved = reservations.get(queue) ?? 0;
    if (queue.length + reserved >= 4096) throw Object.assign(new Error("Message queue full"), {code: "ENOBUFS"});
    const validate = () => {
      if (peers.get(this) !== peer || queues.get(peer) !== queue) invalidTransfer();
    };
    if (transfer.includes(peer)) {
      // A destination transferred to itself is consumed only after successful
      // serialization. Nothing can be delivered to its former queue.
      discardPorts(localMessage(message,transfer,validate));
      process.emitWarning("The target port was posted to itself, and the communication channel was lost");
      return true;
    }
    reservations.set(queue,reserved + 1);
    try {
      queue.push(localMessage(message,transfer,validate));
    } finally {
      if (reserved) reservations.set(queue,reserved);
      else reservations.delete(queue);
    }
    peer.#schedule();
    return true;
  }
  #schedule() {
    finishIfDrained(this);
    if (closing.has(this) || this.#scheduled || !this.#started || !queues.get(this)?.length) return;
    this.#scheduled = true;
    setImmediate(() => {
      this.#scheduled = false;
      if (closing.has(this) || !this.#started) return;
      const entry = queues.get(this)?.shift();
      if (!entry) return;
      try {
        this.#emit("message",entry.message,entry);
      } finally { this.#schedule(); }
    });
  }
  #dispatch = (event:MessageEvent) => this.#handler?.(event);
  #dispatchError = (event:MessageEvent) => this.#errorHandler?.(event);
  get onmessageerror() { return this.#errorHandler; }
  set onmessageerror(fn:((event:MessageEvent)=>void)|null) {
    this.#errorHandler=typeof fn==="function" ? fn : null;
    setMessageHandler(this,"messageerror",this.#dispatchError,!!this.#errorHandler);
  }
  set onmessage(fn: ((event:MessageEvent)=>void) | null) {
    this.#handler = typeof fn==="function" ? fn : null;
    setMessageHandler(this,"message",this.#dispatch,!!this.#handler);
  }
  get onmessage() { return this.#handler; }
  #start() { this.#started = true; this.#schedule(); }
  start() { this.#start(); }
  ref() {
    if (!references.has(this) && !closing.has(this) && queues.has(this)) {
      references.add(this);
      if (references.size === 1) updateReference?.();
    }
  }
  unref() { unreference(this); }
  hasRef() { return references.has(this); }
  close(callback?: () => void) {
    if (!queues.has(this)) return;
    if (typeof callback === "function") this.once("close", callback);
    if (closing.has(this)) return;
    connections.get(this)?.close();
    connections.delete(this);
    const peer = peers.get(this);
    peers.delete(this);
    if (peer) peers.delete(peer);
    finishClose(this);
    if (peer) {
      pendingClose.add(peer);
      peer.#schedule();
    }
  }
}

const closePort = Port.prototype.close;
function localMessage(value:unknown,transfer:unknown[],validate?:()=>void):Entry {
  const ports:MessagePort[] = [];
  const unused:MessagePort[] = [];
  const message = cloneForPort(value,transfer,validate,{ports,unused});
  if (!unused.length) return {message,ports};
  return {message,ports,releaseUnused() {
    for (const port of unused) closePort.call(port);
  }};
}
function discardPorts(entry:Entry,target?:MessagePort) {
  // A link can release all tickets in one bounded control frame.
  if (Object.hasOwn(entry,"discard")) {
    try { entry.discard!(); }
    catch (error) {
      if (!target) throw error;
      target.emit("messageerror",error);
    }
    return;
  }
  if (!Object.hasOwn(entry,"ports") || !entry.ports) return;
  for (const port of entry.ports) closePort.call(port);
}

function invalidPort() {
  return Object.assign(new TypeError("Illegal constructor"),{code:"ERR_CONSTRUCT_CALL_INVALID"});
}
for (const key of ["onmessage","onmessageerror"]) {
  Object.defineProperty(Port.prototype,key,{enumerable:true});
}
export type MessagePort=Port;
export const MessagePort=new Proxy(Port,{apply(){throw invalidPort();}});
class Channel {
  readonly port1 = new MessagePort(token);
  readonly port2 = new MessagePort(token, this.port1);
}
export const MessageChannel=new Proxy(Channel,{apply(){
  throw Object.assign(new TypeError("MessageChannel requires new"),{code:"ERR_CONSTRUCT_CALL_REQUIRED"});
}});
for(const [ctor,name] of [[MessagePort,"MessagePort"],[MessageChannel,"MessageChannel"]] as const) {
  Object.defineProperty(ctor,"name",{value:name,configurable:true});
  Object.defineProperty(ctor.prototype,"constructor",{value:ctor,configurable:true,writable:true});
  Object.defineProperty(ctor.prototype,Symbol.toStringTag,{value:name,configurable:true});
}
export function receiveMessageOnPort(port: MessagePort|BroadcastChannel) {
  if (isOpenBroadcastChannel(port)) return receiveBroadcast(port);
  if (!isPort(port)) throw Object.assign(new TypeError('The "port" argument must be a MessagePort instance'),{code:"ERR_INVALID_ARG_TYPE"});
  // Already dispatched entries precede any packets still in the native FIFO.
  const entry = queues.get(port)?.shift() ?? connections.get(port)?.receive?.();
  finishIfDrained(port);
  // The synchronous API returns only the value, never MessageEvent.ports.
  if (entry) releaseUnused(entry,port);
  return entry && {message:entry.message};
}
function releaseUnused(entry:Entry,port:MessagePort) {
  if (!Object.hasOwn(entry,"releaseUnused")) return;
  try { entry.releaseUnused!(); }
  catch (error) { port.emit("messageerror",error); }
}

function invalidTransfer():never {
  throw new DomError("Invalid, busy, or already transferred MessagePort","DataCloneError");
}
function localEndpoint(port:MessagePort) {
  const peer = peers.get(port);
  const queue = queues.get(port);
  const peerQueue = peer && queues.get(peer);
  if (!peer || !queue || !peerQueue || reservations.has(queue) || reservations.has(peerQueue)) return;
  return {peer,queue};
}

// In one realm the queue itself can move, including unread transferred ports.
// Stage all replacements first so transferring both halves preserves the pair.
registerPortCodec({
  has:item => isPort(item),
  prepare(items,copies) {
    const plans = items.map(port => {
      if (!isPort(port) || copies.has(port)) invalidTransfer();
      const endpoint = localEndpoint(port);
      if (!endpoint) invalidTransfer();
      const target = new MessagePort(token);
      copies.set(port,target);
      return {port,target,...endpoint};
    });
    return {
      validate() {
        for (const {port,peer,queue} of plans) {
          const endpoint = localEndpoint(port);
          if (endpoint?.peer !== peer || endpoint.queue !== queue) invalidTransfer();
        }
      },
      commit(used,mail) {
        for (const {port,target,peer,queue} of plans) {
          const other = (copies.get(peer) as MessagePort|undefined) ?? peer;
          peers.delete(port);
          peers.set(target,other);
          peers.set(other,target);
          queues.set(target,queue);
          queues.set(port,[]);
        }
        for (const {port} of plans) finishClose(port);
        // A DOM listener can use transfer-list entries absent from the
        // message. structuredClone has only the cloned value as a result.
        for (const {target} of plans) {
          if (mail) append.call(mail.ports,target);
          if (setHas.call(used,target)) continue;
          if (mail) append.call(mail.unused,target);
          else closePort.call(target);
        }
      },
    };
  },
});

export const portInboxLimit = 16;

// A getter in workerData or another launch option may synchronously consume
// and replace an entry. Compare the entries themselves, even for equal values.
export function preparePort(port: MessagePort, limit: number) {
  const endpoint = localEndpoint(port);
  if (!endpoint) return;
  const {peer,queue} = endpoint;
  if (queue.length > limit || queue.some(entry => entry.ports?.length)) return;
  const entries = queue.slice();
  const valid = () => {
    const current = localEndpoint(port);
    return current?.peer === peer && current.queue === queue && queue.length === entries.length &&
      entries.every((entry,index) => queue[index] === entry);
  };
  const move = (connection: Connection) => {
    peers.delete(port);
    peers.delete(peer);
    connections.set(peer,connection);
    queue.length = 0;
    return () => finishClose(port);
  };
  return {peer, messages:entries.map(entry => entry.message), valid, move};
}

export function queuedMessages(port:MessagePort) { return queues.get(port)?.length ?? 0; }
export function enqueuePort(port:MessagePort|undefined,entry:Entry,full:boolean) {
  const queue = port && queues.get(port);
  if (!port || !queue || closing.has(port) || pendingClose.has(port)) return discardPorts(entry,port);
  if (full || queue.length >= portInboxLimit) {
    discardPorts(entry);
    port.emit("messageerror",Object.assign(new Error("Worker port inbox full"),{code:"ENOBUFS"}));
    return;
  }
  queue.push(entry);
  schedulePort(port);
}
// An offer that was never delivered has no reader to drain its queue.
// Local disposal also releases any transfers owned by unread entries.
export function discardPort(port:MessagePort) {
  connections.delete(port);
  finishClose(port);
}
export function endPort(port:MessagePort) {
  connections.delete(port);
  pendingClose.add(port);
  schedulePort(port);
}
