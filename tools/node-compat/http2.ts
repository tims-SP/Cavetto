// Spec: docs/specs/node-compat.md
// Rust h2 owns framing, flow control and connection state. Delivery to JS is bounded.
export {sensitiveHeaders, getDefaultSettings, getPackedSettings, getUnpackedSettings} from "./http2-settings.ts";
import {EventEmitter} from "node:events";
import {Buffer} from "node:buffer";
import {Duplex} from "node:stream";
import {bindDuplex, type Transport} from "./http2-duplex.ts";
import {rpc, sockets, servers} from "./bridge.cjs";
import {Server,validateHeaderName,validateHeaderValue} from "node:http";
import {dispatch, priority, disconnected, sessionFor, Http2ServerRequest, Http2ServerResponse} from "./http2-compat.ts";
export {Http2ServerRequest, Http2ServerResponse};
import {isIP} from "./net.cjs";
import {promises as dns} from "./dns.cjs";

import {authority,rawFields,wireOrder,validateFields,markPairs,receivedFields,requestFields,type Fields as Headers,type Pair,type Input} from "./http2-headers.ts";
type Result = {sensitive?:string[]} & ({headers: Headers; raw:string[];order:string[];endStream: boolean} |
  {error: string; code?:string; rstCode?:number} | {information:Headers} | {data:string} | {trailers:Headers|null});
type Options = {strictSingleValueFields?:boolean; createConnection?:(origin:URL,options:Options)=>Transport; rejectUnauthorized?: boolean; servername?: string; key?: unknown; cert?: unknown};
export const constants = Object.freeze(require("./linux-constants.json").http2 as typeof import("node:http2").constants);

function failure(code: string) { return Object.assign(new Error(code), {code}); }

class ClientStream extends Duplex {
  readonly id:number;
  #chunks: Buffer[] = [];
  #size = 0;
  #trailers: ((pairs:Pair[])=>void)|undefined;
  deferred=false;
  rstCode=0;
  constructor(readonly session:ClientSession,readonly headers:Headers,readonly waitForTrailers:boolean,readonly pushed:boolean,id:number) { super();this.id=id; }
  priority() { priority(); }
  get sentHeaders() { return this.pushed ? undefined : this.headers; }
  sentTrailers?:Headers;
  endAfterHeaders=false;
  endStream=false;
  sendTrailers(fields:Headers) {
    if(this.destroyed) throw failure("ERR_HTTP2_INVALID_STREAM");
    if(this.sentTrailers) throw failure("ERR_HTTP2_TRAILERS_ALREADY_SENT");
    const submit=this.#trailers;
    if (!submit) throw failure("ERR_HTTP2_TRAILERS_NOT_READY");
    validateFields(fields,"trailers",this.session.strict);
    const pairs:[string,string][]=[];
    for (const [name,value] of Object.entries(fields)) {
      validateHeaderName(name);
      for(const item of Array.isArray(value) ? value : [value]) {
        validateHeaderValue(name,String(item));
        pairs.push([name.toLowerCase(),String(item)]);
      }
    }
    this.#trailers=undefined;
    this.sentTrailers=fields;
    submit(markPairs(fields,pairs));
  }
  override _read() { /* Native frames are pushed within the per-stream byte limit. */ }
  override _write(chunk: Buffer, _encoding: string, done: (error?: Error) => void) {
    this.#size += chunk.length;
    if (this.#size > 256 * 1024) return done(failure("ERR_HTTP2_OUT_OF_STREAMS"));
    this.#chunks.push(Buffer.from(chunk));
    done();
  }
  override _final(done: (error?: Error) => void) {
    if(this.pushed) return done();
    const body = Buffer.concat(this.#chunks).toString("base64");
    this.#chunks = [];
    if (this.waitForTrailers && this.listenerCount("wantTrailers")) {
      this.#trailers=pairs=>{ this.session.submit(this,body,pairs);done(); };
      this.emit("wantTrailers");
    } else {
      this.session.submit(this,body);
      done();
    }
  }
  deliver(result: Result) {
    if (this.destroyed) return;
    if ("error" in result) { this.rstCode=result.rstCode??0;this.destroy(Object.assign(new Error(result.error),{code:result.code})); return; }
    if ("information" in result) {
      if (result.information[":status"]===100) this.emit("continue");
      this.emit("headers",receivedFields(result.information,result.sensitive),4);
      return;
    }
    if ("headers" in result) {
      this.endAfterHeaders=result.endStream;
      this.emit(this.pushed?"push":"response", receivedFields(result.headers,result.sensitive), result.endStream ? 5 : 4,rawFields(result.raw,result.order));
      return;
    }
    if ("data" in result) {
      this.push(Buffer.from(result.data,"base64"));
      return;
    }
    if (result.trailers) this.emit("trailers", receivedFields(result.trailers,result.sensitive));
    this.push(null);
    if(!this.readableLength) this.read(0);
  }
}

class ClientSession extends EventEmitter {
  #id: number | undefined;
  #streamId=1;
  #transport?:ReturnType<typeof bindDuplex>;
  readonly type=1;
  get socket() { return this.#transport?.view; }
  get encrypted() { return this.socket ? !!this.socket.encrypted : this.origin.protocol==="https:"; }
  get alpnProtocol() { return this.encrypted ? "h2" : "h2c"; }
  #pending = new Map<number, ClientStream>();
  #queue = new Map<ClientStream, [string|undefined,Pair[]|undefined]>();
  closed = false;
  destroyed = false;
  connecting = true;
  readonly strict:boolean;
  constructor(readonly origin: URL, options: Options) {
    super();
    this.strict=options.strictSingleValueFields!==false;
    if (options.createConnection) {
      const socket=options.createConnection(origin,options);
      this.#transport=bindDuplex(socket,false);
      this.#id=this.#transport.id;
      this.#transport.attach(this);
      this.connecting=false;
      return;
    }
    if (options.rejectUnauthorized === false) throw failure("EACCES");
    void this.#open(options).catch(error => this.destroy(error));
  }
  async #open(options: Options) {
    const tls = this.origin.protocol === "https:";
    const host = this.origin.hostname.replace(/^\[|\]$/g, "");
    const ip = host === "localhost" ? "127.0.0.1" : isIP(host) ? host : (await dns.lookup(host)).address;
    if (this.destroyed) return;
    this.#id = rpc("connect", ip, Number(this.origin.port || (tls ? 443 : 80)),
      tls ? options.servername || host : null, tls, true);
    sockets.set(this.#id, this);
  }
  hostConnected() {
    this.connecting = false;
    for (const [stream, args] of this.#queue) this.submit(stream,...args);
    this.#queue.clear();
    this.emit("connect", this, this.socket);
  }
  hostResponse([id, result]: [number, Result|{promised:Headers;sensitive?:string[]}]) {
    if("promised" in result) {
      const stream=new ClientStream(this,result.promised,false,true,-id);
      this.#pending.set(id,stream);
      stream.end();
      this.emit("stream",stream,receivedFields(result.promised,result.sensitive),4);
      return;
    }
    const stream = this.#pending.get(id);
    if ("trailers" in result || "error" in result) this.#pending.delete(id);
    stream?.deliver(result);
    this.#finish();
  }
  hostClosed(reason: string) {
    this.#id = undefined;
    this.destroy(reason && !this.closed ? new Error(reason) : undefined);
  }
  request(input: Input = {}, options: {endStream?: boolean;waitForTrailers?:boolean} = {}) {
    if (this.closed || this.destroyed) throw failure("ERR_HTTP2_INVALID_SESSION");
    if (this.#pending.size >= 16) throw failure("ERR_HTTP2_OUT_OF_STREAMS");
    const headers=requestFields(input,this.origin);
    validateFields(headers,"request",this.strict);
    const stream = new ClientStream(this, headers,!!options.waitForTrailers,false,this.#streamId);
    this.#streamId+=2;
    this.#pending.set(stream.id, stream);
    stream.once("close", () => {
      this.#pending.delete(stream.id);
      this.#queue.delete(stream);
      this.#finish();
    });
    if (options.endStream ?? ["GET", "HEAD", "DELETE"].includes(String(headers[":method"] || "GET"))) {
      stream.endStream=true;
      stream.end();
    } else if(String(headers.expect).toLowerCase()==="100-continue") {
      this.submit(stream,undefined);
    }
    return stream;
  }
  submit(stream: ClientStream, body: string|undefined,trailers?:Pair[]) {
    if (this.destroyed) return;
    if (this.connecting) { this.#queue.set(stream,[body,trailers]); return; }
    const {headers, id} = stream;
    if(!this.#pending.has(id)) return;
    const path = String(headers[":path"] ?? "/");
    const pairs:[string,string][]=[];
    for (const [name, value] of Object.entries(headers)) {
      if (name && !name.startsWith(":") && value!==undefined) {
        for(const item of Array.isArray(value)?value:[value]) pairs.push([name,String(item)]);
      }
    }
    try {
      if (!path.startsWith("/")) {
        throw failure("ERR_HTTP2_INVALID_PSEUDOHEADER");
      }
      if(stream.deferred) {
        rpc("h2_request",this.#id,{id,finish:true,body,trailers});
        return;
      }
      stream.deferred=body===undefined;
      const method=headers[":method"] ?? "GET";
      // The native stream is already connected to the authorized endpoint.
      // :authority is message metadata and never selects a transport.
      const target=String(headers[":authority"] ?? authority(this.origin));
      if(!target || /[\s\\/?#@]/.test(target)) throw failure("ERR_HTTP2_INVALID_PSEUDOHEADER");
      const url=method==="CONNECT"?target:this.origin.protocol+"//"+target+path;
      rpc("h2_request",this.#id,{id,url,method,endStream:stream.endStream,order:wireOrder(headers),headers:markPairs(headers,pairs),body,trailers,deferred:stream.deferred});
    } catch (error) {
      stream.destroy(error instanceof Error ? error : new Error(String(error)));
    }
  }
  close(callback?: () => void) {
    if (callback) this.once("close", callback);
    this.closed = true;
    this.#finish();
  }
  #finish() {
    if (this.closed && !this.#pending.size) this.destroy();
  }
  destroy(error?: Error) {
    if (this.destroyed) return;
    const force=!this.closed || !!error;
    this.destroyed = true;
    this.closed = true;
    if(this.#transport) this.#transport.release(force);
    else if (this.#id !== undefined) {
      sockets.delete(this.#id);
      rpc("command", this.#id, "close");
    }
    for (const stream of this.#pending.values()) {
      if (error) stream.destroy(error);
      else {
        stream.push(null);
        if(!stream.readableLength) stream.read(0);
        if(!stream.writableEnded) stream.end();
      }
    }
    this.#pending.clear();
    this.#queue.clear();
    if (error) this.emit("error", error);
    this.emit("close");
  }
}
export function connect(authority: URL | string, options: Options | (() => void) = {}, listener?: () => void) {
  const origin = new URL(authority);
  if (!["http:", "https:"].includes(origin.protocol)) throw failure("ERR_HTTP2_UNSUPPORTED_PROTOCOL");
  if (typeof options === "function") { listener = options; options = {}; }
  const session = new ClientSession(origin, options);
  if (listener) session.once("connect", listener);
  return session;
}

type Handler = (req: Http2ServerRequest, res: Http2ServerResponse) => void;
function server(tls: boolean, options: Options | Handler = {}, listener?: Handler) {
  if (typeof options === "function") { listener = options; options = {}; }
  if (options.key || options.cert) throw failure("EACCES");
  const instance = Object.assign(new Server(), {_tls: tls, _http2: true, strictSingleValueFields:options.strictSingleValueFields!==false, dispatch, _disconnected: disconnected});
  if (!tls) Object.assign(instance,{_acceptDuplex:(socket:Transport)=>acceptDuplex(instance,socket)});
  if (listener) instance.on("request", listener);
  return instance;
}
export function createServer(options?: Options | Handler, listener?: Handler) {
  return server(false, options, listener);
}
export function createSecureServer(options?: Options | Handler, listener?: Handler) {
  return server(true, options, listener);
}

export function performServerHandshake(socket:Transport, _options:Options={}) {
  return acceptDuplex(server(!!socket.encrypted),socket);
}
function acceptDuplex(instance:Server,socket:Transport) {
  const transport=bindDuplex(socket,true);
  const {id}=transport;
  servers.set(id,instance);
  const session=sessionFor(instance,id,transport.view as import("node:net").Socket,false);
  const owner=Object.assign(session,{
    close(callback?:()=>void) {
      if(callback) session.once("close",callback);
      if(session.closed) return;
      session.closed=true;
      rpc("h2_control",id,"stop");
    },
    destroy(error?:Error) {
      if(session.destroyed) return;
      servers.delete(id);
      transport.release(!session.closed || !!error);
      disconnected.call(instance,id);
      if(error) session.emit("error",error);
    },
    hostClosed(reason:string) {
      session.closed=true;
      owner.destroy(reason ? new Error(reason) : undefined);
    },
  });
  transport.attach(owner);
  instance.emit("session",owner);
  process.nextTick(()=>{ if(!session.destroyed) session.emit("connect",session,session.socket); });
  return owner;
}
