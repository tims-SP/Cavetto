// Spec: docs/specs/node-compat.md
import {EventEmitter} from "node:events";
import {BroadcastChannel,receiveBroadcast} from "./broadcast.ts";
import {notifyPort,type MessageEvent} from "./message-events.ts";
import type {WorkerTransfer} from "./thread-message.ts";

const token = Symbol("MessageChannel");
type Entry = {message: unknown};
type Connection = {
  postMessage(value:unknown,transfer:WorkerTransfer):void;
  close():void;
  receive?():Entry|undefined;
};
const connections = new WeakMap<MessagePort,Connection>();
let referenced = 0;
export function portsBusy() { return referenced > 0; }
export function connectPort(connection:Connection) {
  const port = new MessagePort(token);
  connections.set(port,connection);
  return port;
}
const queues = new WeakMap<MessagePort, Entry[]>();
const pendingClose = new WeakSet<MessagePort>();
const closing = new WeakSet<MessagePort>();

function finishClose(port: MessagePort) {
  if (closing.has(port) || !queues.has(port)) return;
  closing.add(port);
  pendingClose.delete(port);
  port.unref();
  const finish = () => {
    queues.delete(port);
    closing.delete(port);
    port.emit("close");
  };
  if (typeof setImmediate === "function") setImmediate(finish);
  else process.nextTick(finish);
}

function finishIfDrained(port: MessagePort) {
  if (pendingClose.has(port) && queues.get(port)?.length === 0) finishClose(port);
}

/** Local peers and the parent link share the same listener and reference state. */
class Port extends EventEmitter {
  #peer: MessagePort | undefined;
  #started = false;
  #referenced = false;
  #scheduled = false;
  #handler: ((event:MessageEvent)=>void)|null=null;
  #errorHandler: ((event:MessageEvent)=>void)|null=null;
  constructor(secret: symbol, peer?: MessagePort) {
    super();
    if (secret !== token) throw invalidPort();
    queues.set(this, []);
    if (peer) {
      this.#peer = peer;
      peer.#peer = this;
    }
    this.on("newListener", name => {
      if (name === "message") { this.ref(); this.start(); }
    });
    this.on("removeListener", name => {
      if (name === "message" && !this.listenerCount("message")) {
        this.unref();
        this.#started = false;
      }
    });
  }
  postMessage(message: unknown, transferList: WorkerTransfer = []) {
    const connection = connections.get(this);
    if (connection) return connection.postMessage(message,transferList);
    const list = transferList && "transfer" in transferList ? transferList.transfer : transferList;
    const transfer = Array.from(list as readonly unknown[] ?? []) as Transferable[];
    const peer = this.#peer;
    if (!peer) return;
    const queue = queues.get(peer);
    if (!queue) return;
    if (queue.length >= 4096) throw Object.assign(new Error("Message queue full"), {code: "ENOBUFS"});
    const cloned = structuredClone(message,{transfer});
    if (this.#peer !== peer || queues.get(peer) !== queue) return;
    queue.push({message: cloned});
    peer.#schedule();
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
      try { this.emit("message", entry.message); }
      finally { this.#schedule(); }
    });
  }
  #dispatch = (data: unknown) => notifyPort(this,"message",data,this.#handler);
  #dispatchError = (data: unknown) => notifyPort(this,"messageerror",data,this.#errorHandler);
  get onmessageerror() { return this.#errorHandler; }
  set onmessageerror(fn:((event:MessageEvent)=>void)|null) {
    if (this.#errorHandler) this.off("messageerror",this.#dispatchError);
    this.#errorHandler=typeof fn==="function" ? fn : null;
    if (this.#errorHandler) this.on("messageerror",this.#dispatchError);
  }
  set onmessage(fn: ((event:MessageEvent)=>void) | null) {
    if (this.#handler) this.off("message", this.#dispatch);
    this.#handler = typeof fn==="function" ? fn : null;
    if (this.#handler) this.on("message", this.#dispatch);
  }
  get onmessage() { return this.#handler; }
  start() { this.#started = true; this.#schedule(); }
  ref() {
    if (!this.#referenced && !closing.has(this) && queues.has(this)) {
      this.#referenced = true;
      referenced++;
    }
  }
  unref() {
    if (this.#referenced) {
      this.#referenced = false;
      referenced--;
    }
  }
  hasRef() { return this.#referenced; }
  close(callback?: () => void) {
    if (closing.has(this) || !queues.has(this)) return;
    if (callback) this.once("close", callback);
    connections.get(this)?.close();
    connections.delete(this);
    const peer = this.#peer;
    this.#peer = undefined;
    if (peer) peer.#peer = undefined;
    finishClose(this);
    if (peer) {
      pendingClose.add(peer);
      peer.#schedule();
    }
  }
}

function invalidPort() {
  return Object.assign(new TypeError("Illegal constructor"),{code:"ERR_CONSTRUCT_CALL_INVALID"});
}
for (const key of ["onmessage","onmessageerror"]) {
  Object.defineProperty(Port.prototype,key,{enumerable:true});
}
type MessagePort=Port;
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
}
export function receiveMessageOnPort(port: MessagePort|BroadcastChannel) {
  if(port instanceof BroadcastChannel) return receiveBroadcast(port);
  if (!(port instanceof MessagePort)) throw Object.assign(new TypeError('The "port" argument must be a MessagePort instance'),{code:"ERR_INVALID_ARG_TYPE"});
  const entry = connections.get(port)?.receive?.() ?? queues.get(port)?.shift();
  finishIfDrained(port);
  return entry;
}
