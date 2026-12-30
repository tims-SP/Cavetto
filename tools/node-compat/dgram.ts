// Spec: docs/specs/node-compat.md. The host binds to one authorized peer.
import {channel} from "./diagnostics.ts";
import {watchAbort} from "./event-abort-listener.ts";
import {EventEmitter} from "node:events";
import {Buffer} from "node:buffer";
import {promisify} from "node:util";
import {received} from "./argument-errors.ts";
import {rawBytes} from "./buffer-read.ts";
import {BlockList,SocketAddress,isIP} from "./net-address.ts";
import {rpc, sockets, write, nextId} from "./bridge.cjs";
import {snapshot, bind} from "./async-context.cjs";

const udpSocketChannel = channel("udp.socket");
type Family = "udp4" | "udp6";
type Options = {type: Family, signal?: AbortSignal, recvBufferSize?: number, sendBufferSize?: number, sendBlockList?: BlockList, receiveBlockList?: BlockList};
type Endpoint = {address: string, port: number, family: "IPv4" | "IPv6"};
type Callback = (error: Error | null, bytes?: number) => void;
type Message = ArrayBufferView | string;
type Listener = (bytes: Buffer, info: Endpoint & {size: number}) => void;
const maxPayload = 65507;
function fail(code: string, message: string) {
  return Object.assign(Error(message), {code});
}

function argument(name:string,expected:string,value:unknown):never {
  throw Object.assign(new TypeError('The "'+name+'" argument must be of type '+expected+'. Received '+received(value)),
    {code:"ERR_INVALID_ARG_TYPE"});
}
function numericAddress(address:string) {
  if (typeof address !== "string") argument("address","string",address);
  if (!isIP(address)) throw Object.assign(new TypeError("Expected a numeric IP address"),{code:"ERR_INVALID_ARG_VALUE"});
}
function portNumber(port:unknown, minimum:number) {
  if ((typeof port !== "string" && typeof port !== "number") || !String(port).trim() ||
      !Number.isInteger(+port) || +port < minimum || +port > 65535)
    throw Object.assign(new RangeError("Invalid socket port"),{code:"ERR_SOCKET_BAD_PORT"});
  return +port;
}
function bufferError(op:string,invalid:boolean) {
  const syscall = "uv_"+op+"_buffer_size";
  const code = invalid ? "EINVAL" : "EBADF";
  const errno = invalid ? -22 : -9;
  const message = invalid ? "invalid argument" : "bad file descriptor";
  return Object.assign(new Error("Could not get or set buffer size: "+syscall+" returned "+code+" ("+message+")"),
    {name:"SystemError",code:"ERR_SOCKET_BUFFER_SIZE",info:{errno,code,message,syscall},errno,syscall});
}

function bufferSizeOption(key: string, value: number | undefined) {
  if (!value) return undefined;
  const name = "options." + key;
  if (typeof value !== "number") throw Object.assign(
    new TypeError('The "'+name+'" property must be of type number. Received '+received(value)),
    {code:"ERR_INVALID_ARG_TYPE"});
  if (!Number.isInteger(value) || value < 0 || value > 0xffffffff) {
    const constraint = Number.isInteger(value) ? ">= 0 && <= 4294967295" : "an integer";
    throw Object.assign(new RangeError('The value of "'+name+'" is out of range. It must be '+constraint+'. Received '+value),
      {code:"ERR_OUT_OF_RANGE"});
  }
  return value;
}
function blockListOption(key: string, value: BlockList | undefined) {
  if (!value) return undefined;
  if (!BlockList.isBlockList(value)) throw Object.assign(
    new TypeError('The "options.'+key+'" property must be an net.BlockList. Received '+received(value)),
    {code:"ERR_INVALID_ARG_TYPE"});
  return value;
}

function bytes(value: unknown, list?: Message[]) {
  if (typeof value === "string") return Buffer.from(value);
  if (!ArrayBuffer.isView(value)) argument(list ? "buffer list arguments" : "buffer",
    "string or an instance of Buffer, TypedArray, or DataView", list ?? value);
  const view = rawBytes(value);
  return Buffer.from(view.buffer, view.byteOffset, view.byteLength);
}

function payload(message: Message | Message[]) {
  if (!Array.isArray(message)) {
    if (typeof message === "string" && message.length > maxPayload) return;
    const data = bytes(message);
    return data.length <= maxPayload ? data : undefined;
  }
  // Validate sparse entries in order. Keep only nonempty views within
  // budget, even for very large arrays of strings or zero-length views.
  const views: Buffer[] = [];
  let size = 0;
  for (let i = 0, n = message.length; i < n; i++) {
    const value = message[i];
    if (typeof value === "string" && value.length > maxPayload-size) {
      size = maxPayload+1;
      continue;
    }
    const part = bytes(value,message);
    size += part.length;
    if (part.length && size <= maxPayload) views.push(part);
  }
  if (size <= maxPayload) return Buffer.concat(views);
}

export class Socket extends EventEmitter {
  readonly type: Family;
  readonly _scope = snapshot();
  #id: number | undefined;
  #local: Endpoint | undefined;
  #peer: Endpoint | undefined;
  readonly #sendBlockList:BlockList | undefined;
  readonly #receiveBlockList:BlockList | undefined;
  #localOnly = false;
  #binding = false;
  #boundAddress = "";
  #destination:Endpoint | undefined;
  readonly #recvSize:number | undefined;
  readonly #sendSize:number | undefined;
  #connecting: Endpoint | undefined;
  #connectCallback: Callback | undefined;
  #connectEvent: Endpoint | undefined;
  #listenCallback: (() => void) | undefined;
  #closed = false;
  #removeAbort: (() => void) | undefined;
  #referenced = true;
  #pending = new Map<number, {callback?: Callback, size: number}>();

  constructor(options: Family | Options, listener?: Listener) {
    super();
    const settings = typeof options === "string" ? {type: options} : options;
    this.type = settings?.type;
    if (this.type !== "udp4" && this.type !== "udp6") throw Object.assign(
      new TypeError("Bad socket type specified. Valid types are: udp4, udp6"),{code:"ERR_SOCKET_BAD_TYPE"});
    this.#recvSize = bufferSizeOption("recvBufferSize", settings.recvBufferSize);
    this.#sendSize = bufferSizeOption("sendBufferSize", settings.sendBufferSize);
    this.#receiveBlockList = blockListOption("receiveBlockList", settings.receiveBlockList);
    this.#sendBlockList = blockListOption("sendBlockList", settings.sendBlockList);
    if (typeof listener === "function") this.on("message", listener);
    const signal = settings.signal;
    if (signal !== undefined) {
      if (!signal || typeof signal !== "object" || !("aborted" in signal)) {
        throw Object.assign(new TypeError('The "options.signal" property must be an instance of AbortSignal. Received '+received(signal)),
          {code:"ERR_INVALID_ARG_TYPE"});
      }
    }
    try {
      if (signal) this.#attachAbort(signal);
      if (udpSocketChannel.hasSubscribers) udpSocketChannel.publish({socket: this});
    } catch (error) {
      // A diagnostics subscriber can bind the socket before another
      // subscriber's error reporter fails to create its TickObject.
      if (this.#id !== undefined) {
        try { this.close(); } catch { /* Preserve the construction error. */ }
      }
      try { this.#detachAbort(); } catch { /* Preserve the construction error. */ }
      throw error;
    }
  }

  #attachAbort(signal: AbortSignal) {
    if (signal.aborted) { this.close(); return; }
    // A foreign signal may invoke the listener while installing it, or
    // throw after registering it. Publish close only once removal is owned.
    let requested = false;
    let close: (() => void) | undefined;
    const remove = watchAbort(signal, () => {
      if (close) close();
      else requested = true;
    });
    this.#removeAbort = () => {
      close = undefined;
      remove();
    };
    close = () => { if (!this.#closed) this.close(); };
    if (requested || signal.aborted) close();
  }

  #detachAbort() {
    const remove = this.#removeAbort;
    this.#removeAbort = undefined;
    remove?.();
  }

  #wildcard() { return this.type === "udp4" ? "0.0.0.0" : "::"; }
  #loopback() { return this.type === "udp4" ? "127.0.0.1" : "::1"; }
  #active() {
    if (this.#closed) throw fail("ERR_SOCKET_DGRAM_NOT_RUNNING", "socket is closed");
  }
  #expectPeer(expected?: Endpoint) {
    this.#active();
    const current = this.#destination ?? this.#connecting;
    if (current === expected) return;
    if (current) throw fail("ERR_SOCKET_DGRAM_IS_CONNECTED", "Already connected");
    throw fail("ERR_SOCKET_DGRAM_NOT_CONNECTED", "Not connected");
  }
  #numericPeer(address: string) {
    // Match equivalent numeric IPv6 spellings to the granted endpoint,
    // without resolving names or discarding a caller's zone identifier.
    return this.type === "udp6" && isIP(address) === 6 && !address.includes("%")
      ? new SocketAddress({family:"ipv6",address}).address : address;
  }
  bind(options: number | {port?: number, address?: string} | (() => void) = 0,
       address?: string | (() => void), callback?: () => void) {
    this.#active();
    if (this.#id !== undefined) throw fail("ERR_SOCKET_ALREADY_BOUND", "socket already bound");
    if (typeof address === "function") { callback = address; address = undefined; }
    if (typeof options === "function") { callback = options; options = 0; }
    const port = typeof options === "object" ? options.port ?? 0 : options;
    const requested = typeof options === "object" ? options.address : address;
    const host = requested === "" || requested == null ? this.#wildcard() : requested;
    this.#bind(host,portNumber(port,0),false,callback);
    return this;
  }
  bindSync(options:{port?:number,address?:string}={}) {
    this.#active();
    if (this.#id !== undefined) throw fail("ERR_SOCKET_ALREADY_BOUND","socket already bound");
    if (!options || typeof options !== "object" || Array.isArray(options)) argument("options","object",options);
    const port = portNumber(options.port ?? 0,0);
    const address = options.address || this.#wildcard();
    numericAddress(address);
    this.#bind(address,port,true);
    return this.address();
  }
  #releaseBinding() {
    const id = this.#id;
    if (id === undefined) return;
    this.#id = this.#local = this.#peer = undefined;
    this.#localOnly = this.#binding = false;
    this.#boundAddress = "";
    sockets.delete(id);
    rpc("command",id,"close");
  }
  #bind(host:string,port:number,sync:boolean,callback?:()=>void) {
    // A wildcard inside an instance refers to all its local endpoints. Never
    // request an OS-wide listener or expose another app's datagrams.
    const wildcard = host === this.#wildcard();
    const endpoint = new SocketAddress({family:this.type==="udp4"?"ipv4":"ipv6",address:wildcard?this.#loopback():host,port});
    type Binding = {id:number,local:Endpoint,peer:Endpoint};
    let bound:Binding;
    this.#active();
    if (this.#id !== undefined) throw fail("ERR_SOCKET_ALREADY_BOUND", "socket already bound");
    try { bound = rpc("udp_bind",endpoint.address,endpoint.port) as Binding; }
    catch (error) {
      if (error instanceof Error) Object.assign(error,{syscall:"bind",address:host,port});
      throw error;
    }
    // Reserve the id for close() and nested bind() immediately, but
    // publish no writable endpoint until synchronous init hooks return.
    this.#id = bound.id;
    try {
      if (!this.#referenced) this.#reference(false);
      if (this.#recvSize !== undefined) this.#setBuffer("recv",this.#recvSize);
      if (this.#sendSize !== undefined) this.#setBuffer("send",this.#sendSize);
      if (!rpc("command",bound.id,"resume")) throw fail("EACCES","datagram socket unavailable");
      process.nextTick(()=>{
        if (this.#id !== bound.id || this.#closed) return;
        this.#binding = false;
        try {
          this.#listenCallback = undefined;
          this.emit("listening");
        } finally {
          const peer = this.#connecting;
          if (peer && !this.#closed) this.#finishConnect(peer);
        }
      });
      this.#active();
      if (callback) {
        this.once("listening",callback);
        if (this.#closed) this.removeListener("listening",callback);
        this.#active();
        this.#listenCallback = callback;
      }
      this.#binding = !sync;
      this.#localOnly = bound.peer.port === 0;
      this.#peer = bound.peer;
      this.#boundAddress = bound.local.address;
      this.#local = wildcard ? {...bound.local,address:host} : bound.local;
      sockets.set(bound.id,this);
    } catch (error) {
      try { this.#releaseBinding(); } catch { /* Preserve the bind failure. */ }
      throw error;
    }
  }

  #checkPeer(port: number, address: string, expected?: Endpoint) {
    // Buffer-list getters, BlockList.check and bind hooks may disconnect
    // and reconnect this socket before a send reaches the host.
    this.#expectPeer(expected);
    const implicit = !this.#local;
    if (implicit) {
      this.bind();
      this.#expectPeer(expected);
    }
    if (this.#localOnly && this.#boundAddress === address && Number.isInteger(port) && port > 0 && port <= 65535) return;
    if (port !== this.#peer?.port || address !== this.#peer.address) {
      if (implicit && !this.#pending.size) this.#releaseBinding();
      throw fail("EACCES", "datagram destination is outside the granted pair");
    }
  }

  #blocked(address:string, callback?:Callback) {
    if (!this.#sendBlockList?.check(address,this.type === "udp4" ? "ipv4" : "ipv6")) return false;
    const error = fail("ERR_IP_BLOCKED","IP address is blocked: "+address);
    process.nextTick(()=>callback ? callback(error) : this.emit("error",error));
    return true;
  }
  connect(port: number, address: string | Callback = this.#loopback(), callback?: Callback) {
    port = portNumber(port,1);
    if (typeof address === "function") { callback = address; address = this.#loopback(); }
    if (typeof address !== "string") argument("address","string",address);
    if (this.#destination || this.#connecting) throw fail("ERR_SOCKET_DGRAM_IS_CONNECTED", "socket already connected");
    this.#active();
    if (callback && typeof callback !== "function") argument("listener","function",callback);
    address = this.#numericPeer(address || this.#loopback());
    if (this.#blocked(address,callback)) return;
    const implicit = !this.#local;
    this.#checkPeer(port, address);
    const destination = {...this.#peer!, address, port};
    if (this.#binding) this.#connecting = destination;
    else this.#finishConnect(destination);
    if (typeof callback === "function" && !this.#closed &&
        (this.#connecting === destination || this.#destination === destination)) {
      const listener = callback;
      const wrapped: Callback = (...args: Parameters<Callback>) => {
        if (this.#connectCallback !== wrapped ||
            (this.#connectEvent !== undefined && this.#connectEvent !== destination)) return;
        this.#connectCallback = undefined;
        this.removeListener("connect",wrapped);
        if (!this.#closed && (this.#destination === destination || this.#connecting === destination)) {
          listener.apply(this,args);
        }
      };
      this.#connectCallback = wrapped;
      try {
        this.on("connect",wrapped);
        if (this.#connectCallback !== wrapped) this.removeListener("connect",wrapped);
      } catch (error) {
        if (this.#connectCallback === wrapped) {
          this.#connectCallback = this.#connecting = this.#destination = undefined;
          if (implicit && !this.#pending.size) this.#releaseBinding();
        }
        throw error;
      }
    }
  }
  #finishConnect(destination:Endpoint, sync=false) {
    this.#connecting = undefined;
    this.#destination = destination;
    try {
      process.nextTick(()=>{
        if (this.#closed || (!sync && this.#destination !== destination)) return;
        const previous = this.#connectEvent;
        this.#connectEvent = destination;
        try { this.emit("connect"); }
        finally { this.#connectEvent = previous; }
      });
    } catch (error) {
      if (this.#destination === destination) {
        try { this.disconnect(); } catch { /* Preserve the scheduling error. */ }
      }
      throw error;
    }
  }
  connectSync(port:number, address:string=this.#loopback()) {
    this.#active();
    const n = portNumber(port,1);
    if (this.#destination || this.#connecting) throw fail("ERR_SOCKET_DGRAM_IS_CONNECTED","socket already connected");
    if (address == null || address === "") address = this.#loopback();
    numericAddress(address);
    if (this.#binding) throw fail("ERR_SOCKET_ALREADY_BOUND","asynchronous bind in progress");
    const family = this.type === "udp4" ? "IPv4" : "IPv6";
    const ip = new SocketAddress({family,address}).address;
    if (this.#sendBlockList?.check(ip,family)) throw fail("ERR_IP_BLOCKED","IP address is blocked: "+ip);
    this.#expectPeer();
    if (this.#binding) throw fail("ERR_SOCKET_ALREADY_BOUND","asynchronous bind in progress");
    const implicit = !this.#local;
    if (implicit) this.#bind(this.#loopback(),0,true);
    // A local UDP connect selects a peer without sending a packet. All writes
    // still require a live socket owned by this instance at that address.
    try {
      if (!this.#localOnly || !ip.startsWith("127.")) this.#checkPeer(n,ip);
      this.#finishConnect({address:ip,port:n,family},true);
    } catch (error) {
      if (implicit && !this.#destination && !this.#pending.size) {
        try { this.#releaseBinding(); } catch { /* Preserve the connect failure. */ }
      }
      throw error;
    }
  }
  disconnect() {
    this.remoteAddress();
    const wrapped = this.#connectCallback;
    this.#connectCallback = undefined;
    this.#destination = undefined;
    if (wrapped) this.removeListener("connect",wrapped);
  }
  address() {
    this.#active();
    if (!this.#local) throw Object.assign(fail("EBADF", "getsockname EBADF"),{syscall:"getsockname",errno:-9});
    return {...this.#local};
  }
  remoteAddress() {
    this.#active();
    if (!this.#destination) throw fail("ERR_SOCKET_DGRAM_NOT_CONNECTED", "socket is not connected");
    return {...this.#destination};
  }
  #buffer(op:"recv"|"send", size?:number):number {
    if (this.#id === undefined || this.#closed) throw bufferError(op,false);
    if (size !== undefined && size > 0x7fffffff) throw bufferError(op,true);
    return rpc("udp_option",this.#id,op,size || null) as number;
  }
  #setBuffer(op:"recv"|"send",size:number) {
    if (!Number.isInteger(size) || size < 0)
      throw Object.assign(new TypeError("Buffer size must be a positive integer"),{code:"ERR_SOCKET_BAD_BUFFER_SIZE"});
    this.#buffer(op,size);
  }
  getRecvBufferSize() { return this.#buffer("recv"); }
  getSendBufferSize() { return this.#buffer("send"); }
  setRecvBufferSize(size:number) { this.#setBuffer("recv",size); }
  setSendBufferSize(size:number) { this.#setBuffer("send",size); }
  #option(name:string,key:string,value:number) {
    if (this.#id === undefined || this.#closed) throw fail("EBADF",name+" EBADF");
    try { rpc("udp_option",this.#id,key,value); }
    catch (error) {
      if (error instanceof Error && "code" in error) error.message = name+" "+String(error.code);
      throw error;
    }
  }
  #reference(active:boolean) {
    this.#referenced=active;
    if (!this.#closed && this.#id!==undefined) rpc("socket_option",this.#id,"ref",active);
    return this;
  }
  ref() { return this.#reference(true); }
  unref() { return this.#reference(false); }

  #multicast(method:string,op:"interface"|"add"|"drop",group:string,iface:string,source?:string) {
    if (this.#closed) throw fail("ERR_SOCKET_DGRAM_NOT_RUNNING","Not running");
    if (op==="interface") {
      if (typeof iface!=="string") argument("interfaceAddress","string",iface);
      if (this.#id===undefined) throw fail("EBADF",method+" EBADF");
    } else {
      if (method.endsWith("SourceSpecificMembership")) {
        if (typeof source!=="string") argument("sourceAddress","string",source);
        if (typeof group!=="string") argument("groupAddress","string",group);
      } else if (!group) {
        throw Object.assign(TypeError('The "multicastAddress" argument must be specified'),{code:"ERR_MISSING_ARGS"});
      }
      if (!isIP(group) || (source!==undefined && !isIP(source))) throw fail("EINVAL",method+" EINVAL");
      if (this.#id===undefined) this.#bind(this.#wildcard(),0,true);
    }
    try { rpc("udp_multicast",this.#id,op,group,iface,source??null); }
    catch (error) {
      if (error instanceof Error && "code" in error) error.message=method+" "+String(error.code);
      throw error;
    }
  }
  setMulticastInterface(iface:string) {
    this.#multicast("setMulticastInterface","interface","",iface);
  }
  addMembership(group:string,iface="") {
    this.#multicast("addMembership","add",group,iface);
  }
  dropMembership(group:string,iface="") {
    this.#multicast("dropMembership","drop",group,iface);
  }
  addSourceSpecificMembership(source:string,group:string,iface="") {
    this.#multicast("addSourceSpecificMembership","add",group,iface,source);
  }
  dropSourceSpecificMembership(source:string,group:string,iface="") {
    this.#multicast("dropSourceSpecificMembership","drop",group,iface,source);
  }
  setTTL(ttl:number) {
    if (typeof ttl !== "number") argument("ttl","number",ttl);
    this.#option("setTTL","ttl",Math.trunc(ttl));
    return ttl;
  }
  setMulticastTTL(ttl:number) {
    if (typeof ttl !== "number") argument("ttl","number",ttl);
    this.#option("setMulticastTTL","multicast_ttl",Math.trunc(ttl));
    return ttl;
  }
  setBroadcast(flag:boolean) { this.#option("setBroadcast","broadcast",Number(!!flag)); }
  setMulticastLoopback(flag:boolean|number) {
    this.#option("setMulticastLoopback","multicast_loop",Number(!!flag));
    return flag;
  }
  sendto(message:Message,offset:number,length:number,port:number,address:string,callback?:Callback) {
    for (const [key,value] of Object.entries({offset,length,port})) {
      if (typeof value !== "number") argument(key,"number",value);
    }
    if (typeof address !== "string") argument("address","string",address);
    this.send(message,offset,length,port,address,...(callback ? [callback] : []));
  }
  getSendQueueCount() { return this.#pending.size; }
  getSendQueueSize() {
    let total = 0;
    for (const entry of this.#pending.values()) total += entry.size;
    return total;
  }

  send(message: Message | Message[], ...args: (number | string | Callback | undefined)[]) {
    // The authorized host socket already exists during async bind. Preserve
    // immediate send(data, cb) without exposing a connected remoteAddress.
    const peer = this.#destination ?? this.#connecting;
    const connected = peer !== undefined;
    const sliced = connected ? typeof args[1] === "number" :
      !!args[3] || (!!args[2] && typeof args[2] !== "function");
    if (sliced) {
      const data = bytes(message);
      const offset = (args[0] as number) >>> 0;
      const length = (args[1] as number) >>> 0;
      const invalid = offset > data.byteLength ? "offset" :
        length > data.byteLength - offset ? "length" : undefined;
      if (invalid !== undefined) throw Object.assign(
        new RangeError('"'+invalid+'" is outside of buffer bounds'),
        {code:"ERR_BUFFER_OUT_OF_BOUNDS"});
      message = data.subarray(offset, offset + length);
    }
    if (connected && ((args[2] && !(sliced && typeof args[2] === "function")) || args[3]))
      throw fail("ERR_SOCKET_DGRAM_IS_CONNECTED", "unexpected destination");
    const data = payload(message);
    const port = connected ? peer.port : portNumber(args[sliced ? 2 : 0],1);
    let address = connected ? peer.address : args[sliced ? 3 : 1];
    let candidate = connected ? args[sliced ? 2 : 0] : args[sliced ? 4 : 2];
    if (connected && sliced && typeof candidate !== "function") candidate = args[4];
    if (typeof address === "function") { candidate = address; address = undefined; }
    const callback = typeof candidate === "function" ? candidate : undefined;
    if (address != null && typeof address !== "string") argument("address","string",address);
    address = this.#numericPeer(address || this.#loopback());
    this.#active();
    if (!data) throw fail("EMSGSIZE", "datagram too large");
    if (this.#blocked(address,callback)) return;
    const entry = {size: data.length, ...(callback && {callback: bind(callback)})};
    const implicit = !this.#local;
    this.#checkPeer(port,address,peer);
    const token = nextId();
    try {
      const accepted = this.#localOnly ? write(this.#id, token, data, port) : write(this.#id, token, data);
      if (!accepted) throw fail(this.#localOnly ? "EACCES" : "ENOBUFS", "datagram destination denied or queue full");
    } catch (error) {
      if (implicit && !this.#pending.size) this.#releaseBinding();
      throw error;
    }
    this.#pending.set(token, entry);
  }

  hostWritten(token: number) {
    const pending = this.#pending.get(token);
    this.#pending.delete(token);
    pending?.callback?.(null, pending.size);
  }
  hostData(data: Uint8Array, port = this.#peer?.port) {
    const remote = this.#peer;
    if (this.#closed || !remote || port === undefined) return;
    const peer = this.#destination ?? this.#connecting;
    try {
      if ((!peer || (port === peer.port && remote.address === peer.address)) &&
          !this.#receiveBlockList?.check(remote.address,remote.family) && !this.#closed &&
          peer === (this.#destination ?? this.#connecting)) {
        this.emit("message", Buffer.from(data.buffer, data.byteOffset, data.byteLength), {...remote, port, size: data.length});
      }
    } finally {
      if (!this.#closed) rpc("command", this.#id, "resume");
    }
  }
  hostClosed(reason: string) {
    if (this.#closed) return;
    this.#closed = true;
    this.#binding = false;
    this.#connecting = undefined;
    this.#destination = undefined;
    const wrapped = this.#connectCallback;
    this.#connectCallback = undefined;
    const listening = this.#listenCallback;
    this.#listenCallback = undefined;
    const pending = Array.from(this.#pending.values());
    this.#pending.clear();
    // An init hook, a removeListener observer or a send callback may
    // throw. Finish retiring every accepted ticket before propagating it.
    const failures: unknown[] = [];
    try {
      process.nextTick(() => {
        try { this.#detachAbort(); }
        finally { this.emit("close"); }
      });
    } catch (error) {
      failures.push(error);
      try { this.#detachAbort(); } catch { /* Preserve the scheduling error. */ }
    }
    try { if (wrapped) this.removeListener("connect",wrapped); }
    catch (error) { failures.push(error); }
    try { if (listening) this.removeListener("listening",listening); }
    catch (error) { failures.push(error); }
    const code = /^(EACCES|ETIMEDOUT|EIO)(?::|$)/.exec(reason)?.[1] ?? "EIO";
    const error = fail(code, reason || "socket closed");
    for (const item of pending) {
      try { item.callback?.(error); }
      catch (failure) { failures.push(failure); }
    }
    if (reason) {
      try { this.emit("error", error); }
      catch (failure) { failures.push(failure); }
    }
    if (failures.length) throw failures[0];
  }
  close(callback?: () => void) {
    if (typeof callback === "function") this.on("close", callback);
    this.#active();
    try { this.#releaseBinding(); }
    finally { this.hostClosed(""); }
    return this;
  }
  async [Symbol.asyncDispose]() {
    if (this.#closed) return;
    await Reflect.apply(promisify(this.close), this, []);
  }
}

export function createSocket(options: Family | Options, listener?: Listener) {
  return new Socket(options, listener);
}
