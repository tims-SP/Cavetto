// Spec: docs/specs/node-compat.md. The host binds to one authorized peer.
import {EventEmitter} from "node:events";
import {Buffer} from "node:buffer";
import {received} from "./argument-errors.ts";
import {BlockList,SocketAddress} from "./net-address.ts";
import {rpc, sockets, write, nextId} from "./bridge.cjs";
import {snapshot, bind} from "./async-context.cjs";

type Family = "udp4" | "udp6";
type Options = {type: Family, signal?: AbortSignal, sendBlockList?: BlockList, receiveBlockList?: BlockList};
type Endpoint = {address: string, port: number, family: "IPv4" | "IPv6"};
type Callback = (error: Error | null, bytes?: number) => void;
type Message = ArrayBufferView | string;
type Listener = (bytes: Buffer, info: Endpoint & {size: number}) => void;
const maxPayload = 65507;
function fail(code: string, message: string) {
  return Object.assign(Error(message), {code});
}

function bytes(value: Message) {
  if (typeof value === "string") return Buffer.from(value);
  if (!ArrayBuffer.isView(value)) throw fail("ERR_INVALID_ARG_TYPE", "datagram must contain bytes or text");
  return Buffer.from(value.buffer, value.byteOffset, value.byteLength);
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
  #connected = false;
  #closed = false;
  #pending = new Map<number, {callback?: Callback, size: number}>();

  constructor(options: Family | Options, listener?: Listener) {
    super();
    const settings = typeof options === "string" ? {type: options} : options;
    this.type = settings.type;
    if (this.type !== "udp4" && this.type !== "udp6") throw fail("ERR_SOCKET_BAD_TYPE", "expected udp4 or udp6");
    for (const key of ["sendBlockList","receiveBlockList"] as const) {
      const list = settings[key];
      if (list != null && !BlockList.isBlockList(list))
        throw Object.assign(new TypeError('The "options.'+key+'" property must be an net.BlockList. Received '+received(list)),{code:"ERR_INVALID_ARG_TYPE"});
    }
    this.#sendBlockList = settings.sendBlockList;
    this.#receiveBlockList = settings.receiveBlockList;
    if (listener) this.on("message", listener);
    const signal = settings.signal;
    if (signal) {
      const abort = () => { if (!this.#closed) this.close(); };
      if (signal.aborted) abort();
      else {
        signal.addEventListener("abort", abort, {once: true});
        this.once("close", () => signal.removeEventListener("abort", abort));
      }
    }
  }

  #loopback() { return this.type === "udp4" ? "127.0.0.1" : "::1"; }
  #active() {
    if (this.#closed) throw fail("ERR_SOCKET_DGRAM_NOT_RUNNING", "socket is closed");
  }
  bind(options: number | {port?: number, address?: string} | (() => void) = 0,
       address?: string | (() => void), callback?: () => void) {
    this.#active();
    if (this.#id !== undefined) throw fail("ERR_SOCKET_ALREADY_BOUND", "socket already bound");
    if (typeof address === "function") { callback = address; address = undefined; }
    if (typeof options === "function") { callback = options; options = 0; }
    const port = typeof options === "object" ? options.port ?? 0 : options;
    const host = (typeof options === "object" ? options.address : address) ?? this.#loopback();
    const endpoint = new SocketAddress({family: this.type === "udp4" ? "ipv4" : "ipv6", address:host, port});
    const bound = rpc("udp_bind", endpoint.address, endpoint.port) as {id: number, local: Endpoint, peer: Endpoint};
    this.#id = bound.id;
    this.#localOnly = bound.peer.port === 0;
    this.#peer = bound.peer;
    this.#local = bound.local;
    sockets.set(bound.id, this);
    if (callback) this.once("listening", callback);
    rpc("command", bound.id, "resume");
    queueMicrotask(() => { if (!this.#closed) this.emit("listening"); });
    return this;
  }

  #checkPeer(port: number, address: string) {
    this.#active();
    if (!this.#local) this.bind();
    if (this.#localOnly && this.#local?.address === address && Number.isInteger(port) && port > 0 && port <= 65535) return;
    if (port !== this.#peer?.port || address !== this.#peer.address) {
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
    if (this.#connected) throw fail("ERR_SOCKET_DGRAM_IS_CONNECTED", "socket already connected");
    if (typeof address === "function") { callback = address; address = this.#loopback(); }
    this.#active();
    if (this.#blocked(address,callback)) return;
    this.#checkPeer(port, address);
    if (this.#localOnly) this.#peer = {...this.#local!, port};
    this.#connected = true;
    if (callback) this.once("connect", callback);
    queueMicrotask(() => { if (this.#connected && !this.#closed) this.emit("connect"); });
  }
  disconnect() {
    this.remoteAddress();
    this.#connected = false;
  }
  address() {
    this.#active();
    if (!this.#local) throw fail("EBADF", "socket is not bound");
    return {...this.#local};
  }
  remoteAddress() {
    this.#active();
    if (!this.#connected) throw fail("ERR_SOCKET_DGRAM_NOT_CONNECTED", "socket is not connected");
    return {...this.#peer};
  }
  getSendQueueCount() { return this.#pending.size; }
  getSendQueueSize() {
    let total = 0;
    for (const entry of this.#pending.values()) total += entry.size;
    return total;
  }

  send(message: Message | Message[], ...args: (number | string | Callback)[]) {
    this.#active();
    const callback = typeof args.at(-1) === "function" ? args.pop() as Callback : undefined;
    let data: Buffer;
    if (Array.isArray(message)) {
      const views = message.map(bytes);
      if (views.reduce((n, v) => n + v.length, 0) > maxPayload) throw fail("EMSGSIZE", "datagram too large");
      data = Buffer.concat(views);
    } else data = bytes(message);
    if (args.length >= (this.#connected ? 2 : 3)) {
      const offset = Number(args.shift()), length = Number(args.shift());
      if (!Number.isInteger(offset) || !Number.isInteger(length) || offset < 0 || length < 0 ||
          offset + length > data.length) throw fail("ERR_OUT_OF_RANGE", "invalid datagram range");
      data = data.subarray(offset, offset + length);
    }
    if (data.length > maxPayload) throw fail("EMSGSIZE", "datagram too large");
    if (this.#connected && args.length) throw fail("ERR_SOCKET_DGRAM_IS_CONNECTED", "unexpected destination");
    const address = this.#connected ? this.#peer!.address : String(args[1] ?? this.#loopback());
    if (this.#blocked(address,callback)) return;
    if (!this.#connected) this.#checkPeer(Number(args[0]),address);
    const token = nextId();
    const port = this.#connected ? this.#peer!.port : Number(args[0]);
    const accepted = this.#localOnly ? write(this.#id, token, data, port) : write(this.#id, token, data);
    if (!accepted) throw fail(this.#localOnly ? "EACCES" : "ENOBUFS", "datagram destination denied or queue full");
    this.#pending.set(token, {size: data.length, ...(callback && {callback: bind(callback)})});
  }

  hostWritten(token: number) {
    const pending = this.#pending.get(token);
    this.#pending.delete(token);
    pending?.callback?.(null, pending.size);
  }
  hostData(data: Uint8Array, port = this.#peer!.port) {
    if (this.#closed) return;
    if ((!this.#connected || port === this.#peer!.port) &&
        !this.#receiveBlockList?.check(this.#peer!.address,this.#peer!.family)) {
      this.emit("message", Buffer.from(data.buffer, data.byteOffset, data.byteLength), {...this.#peer, port, size: data.length});
    }
    if (!this.#closed) rpc("command", this.#id, "resume");
  }
  hostClosed(reason: string) {
    if (this.#closed) return;
    this.#closed = true;
    this.#connected = false;
    const error = fail(reason.startsWith("EACCES") ? "EACCES" : "EIO", reason || "socket closed");
    for (const item of this.#pending.values()) item.callback?.(error);
    this.#pending.clear();
    queueMicrotask(() => this.emit("close"));
    if (reason) this.emit("error", error);
  }
  close(callback?: () => void) {
    this.#active();
    if (callback) this.once("close", callback);
    if (this.#id !== undefined) {
      sockets.delete(this.#id);
      rpc("command", this.#id, "close");
    }
    this.hostClosed("");
    return this;
  }
}

export function createSocket(options: Family | Options, listener?: Listener) {
  return new Socket(options, listener);
}
