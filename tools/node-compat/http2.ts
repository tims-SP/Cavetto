// Spec: docs/specs/node-compat.md
// Rust h2 owns framing, flow control and connection state. Delivery to JS is bounded.
export {sensitiveHeaders, getDefaultSettings, getPackedSettings, getUnpackedSettings} from "./http2-settings.ts";
import {constants, packSessionSettings, SessionControl, type SessionLimits, type Settings, type SettingsCallback, type SessionUpdate} from "./http2-settings.ts";
import {promisify} from "node:util";
import {channel} from "./diagnostics.ts";
import {received} from "./argument-errors.ts";
import {resistAbort} from "./abort.ts";
import type {PingCallback} from "./http2-ping.ts";
import {trackStream} from "./http2-diagnostics.ts";
import {setIdleTimeout,clearIdleTimeout} from "./http2-timeout.ts";
import {kTimeout} from "./timer-key.ts";
import {EventEmitter} from "node:events";
import {Buffer} from "node:buffer";
import {Duplex} from "node:stream";
import {bindDuplex, type Transport} from "./http2-duplex.ts";
import {rpc, sockets, servers} from "./bridge.cjs";
import {Server,validateHeaderName,validateHeaderValue} from "node:http";
import {dispatch, priority, validateStreamClose, disconnected, sessionFor, setServerLimits, receiveControl, Http2ServerRequest, Http2ServerResponse} from "./http2-compat.ts";
export {Http2ServerRequest, Http2ServerResponse};
import {isIP} from "./net.cjs";
import {promises as dns} from "./dns.cjs";

import {authority,expectsContinue,rawFields,wireOrder,validateFields,ordinaryPairs,markPairs,receivedFields,requestFields,pseudoValue,type Fields as Headers,type SentFields,type Pair,type Input} from "./http2-headers.ts";
type Result = {sensitive?:string[]} & ({headers: Headers; raw:string[];order:string[];endStream: boolean} |
  {error: string; code?:string; rstCode?:number} | {information:Headers} | {data:string} | {trailers:Headers|null;pendingUpload?:boolean});
type Options = SessionLimits & {settings?:Settings; strictSingleValueFields?:boolean; createConnection?:(origin:URL,options:Options)=>Transport; rejectUnauthorized?: boolean; servername?: string; key?: unknown; cert?: unknown};
export {constants};

function failure(code: string) { return Object.assign(new Error(code), {code}); }

const onClientStreamCreatedChannel = channel("http2.client.stream.created");
const onClientStreamStartChannel = channel("http2.client.stream.start");
const onClientStreamBodyChunkSentChannel = channel("http2.client.stream.bodyChunkSent");
const onClientStreamBodySentChannel = channel("http2.client.stream.bodySent");
const onClientStreamFinishChannel = channel("http2.client.stream.finish");

const reportBody=Symbol("reportBody");
// Explicit NO_ERROR (0) is different from an implicit destroy/CANCEL.
const resetCodes=new WeakMap<ClientStream,number>();
const resetNames=["NO_ERROR","PROTOCOL_ERROR","INTERNAL_ERROR","FLOW_CONTROL_ERROR","SETTINGS_TIMEOUT",
  "STREAM_CLOSED","FRAME_SIZE_ERROR","REFUSED_STREAM","CANCEL","COMPRESSION_ERROR","CONNECT_ERROR",
  "ENHANCE_YOUR_CALM","INADEQUATE_SECURITY","HTTP_1_1_REQUIRED"];
class ClientStream extends Duplex {
  readonly id:number;
  #chunks: Buffer[] = [];
  #writes: {chunk:Buffer|string,encoding:string}[] = [];
  #size = 0;
  #aborted=false;
  readonly #publishClose:()=>void;
  #trailers: ((pairs:Pair[])=>void)|undefined;
  deferred=false;
  rstCode=0;
  constructor(readonly session:ClientSession,readonly headers:SentFields,readonly waitForTrailers:boolean,readonly pushed:boolean,id:number) {
    super({decodeStrings:false});
    this.id=id;
    this.#publishClose=trackStream(this,"client",()=>resetCodes.has(this));
  }
  priority() { priority(); }
  get sentHeaders() { return this.pushed ? undefined : this.headers; }
  get aborted() { return this.#aborted; }
  [kTimeout]:ReturnType<typeof setTimeout>|undefined;
  setTimeout(ms:number,callback?:()=>void) { return setIdleTimeout(this,ms,callback,this.session); }
  #activity() {
    this[kTimeout]?.refresh();
    this.session[kTimeout]?.refresh();
  }
  close(code=0, callback?:()=>void) {
    validateStreamClose(code,callback);
    if(this.closed || resetCodes.has(this)) return;
    if(callback) this.once("close",callback);
    resetCodes.set(this,code);
    this.rstCode=code;
    clearIdleTimeout(this);
    if(!this.destroyed && !this.writableEnded) {
      this.#aborted=true;
      this.emit("aborted");
      if(!this.destroyed) this.end();
    }
    if(code===constants.NGHTTP2_NO_ERROR || code===constants.NGHTTP2_CANCEL) {
      this.destroy();
    } else {
      const name=resetNames[code];
      this.destroy(Object.assign(new Error("Stream closed with error code "+(name ? "NGHTTP2_"+name : code)),
        {code:"ERR_HTTP2_STREAM_ERROR"}));
    }
    this.#publishClose();
  }
  override _destroy(err:Error|null,done:(error:Error|null)=>void) {
    clearIdleTimeout(this);
    this.#chunks=[];
    this.#writes=[];
    this.#trailers=undefined;
    if(!this.writableEnded && !this.#aborted) {
      this.#aborted=true;
      this.emit("aborted");
    }
    done(err);
  }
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
  override _write(chunk: Buffer|string, encoding: BufferEncoding, done: (error?: Error) => void) {
    const bytes=typeof chunk==="string" ? Buffer.from(chunk,encoding) : Buffer.from(chunk);
    this.#size += bytes.length;
    if (this.#size > 256 * 1024) return done(failure("ERR_HTTP2_OUT_OF_STREAMS"));
    this.#chunks.push(bytes);
    this.#activity();
    if(onClientStreamBodyChunkSentChannel.hasSubscribers) {
      this.#writes.push(typeof chunk==="string" ? {chunk,encoding} : {chunk:bytes,encoding:"buffer"});
    }
    done();
  }
  [reportBody]() {
    this.#activity();
    const writes=this.#writes;
    this.#writes=[];
    const first=writes[0];
    if(first && onClientStreamBodyChunkSentChannel.hasSubscribers) {
      const writev=writes.length>1;
      const data=!writev ? first.chunk :
        writes.every(x=>Buffer.isBuffer(x.chunk)) ? writes.map(x=>x.chunk) : writes;
      onClientStreamBodyChunkSentChannel.publish({stream:this,writev,data,encoding:writev?"":first.encoding});
    }
    if(onClientStreamBodySentChannel.hasSubscribers) onClientStreamBodySentChannel.publish({stream:this});
  }
  override _final(done: (error?: Error) => void) {
    if(this.pushed || resetCodes.has(this)) return done();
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
    this[kTimeout]?.refresh();
    if ("error" in result) { this.rstCode=result.rstCode??0;this.destroy(Object.assign(new Error(result.error),{code:result.code})); return; }
    if ("information" in result) {
      if (result.information[":status"]===100) this.emit("continue");
      this.emit("headers",receivedFields(result.information,result.sensitive),4);
      return;
    }
    if ("headers" in result) {
      this.endAfterHeaders=result.endStream;
      const ps=receivedFields(result.headers,result.sensitive);
      const flags=result.endStream ? 5 : 4;
      if(onClientStreamFinishChannel.hasSubscribers) onClientStreamFinishChannel.publish({stream:this,headers:ps,flags});
      this.emit(this.pushed?"push":"response", ps, flags,rawFields(result.raw,result.order));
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

Object.defineProperty(ClientStream,"name",{value:"ClientHttp2Stream"});

class ClientSession extends EventEmitter {
  #id: number | undefined;
  #streamId=1;
  #transport?:ReturnType<typeof bindDuplex>;
  readonly type=1;
  [kTimeout]:ReturnType<typeof setTimeout>|undefined;
  setTimeout(ms:number,callback?:()=>void) { return setIdleTimeout(this,ms,callback); }
  #control:SessionControl;
  ping(payload:ArrayBufferView|PingCallback|undefined, callback?:PingCallback) {
    return this.#control.pings.ping(payload, callback);
  }
  settings(settings:Settings, callback?:SettingsCallback) { this.#control.request(settings, callback); }
  setLocalWindowSize(size:number) { this.#control.setWindow(size); }
  get localSettings() { return this.#control.local; }
  get remoteSettings() { return this.#control.remote; }
  get pendingSettingsAck() { return this.#control.pending; }
  get socket() { return this.#transport?.view; }
  get encrypted() { return this.socket ? !!this.socket.encrypted : this.origin.protocol==="https:"; }
  get alpnProtocol() { return this.encrypted ? "h2" : "h2c"; }
  #pending = new Map<number, ClientStream>();
  #admitted = new WeakSet<ClientStream>();
  #responseEnded = new WeakSet<ClientStream>();
  #queue = new Map<ClientStream, [string|undefined,Pair[]|undefined]>();
  closed = false;
  destroyed = false;
  connecting = true;
  readonly strict:boolean;
  constructor(readonly origin: URL, options: Options) {
    super();
    this.#control = new SessionControl(this, (name, value) => {
      rpc("h2_update", this.#id, "client", name, value);
      this[kTimeout]?.refresh();
    }, options);
    this.strict=options.strictSingleValueFields!==false;
    if (options.createConnection) {
      if(rpc("h2_origin", "", null, true)) throw failure("EACCES");
      const settings=packSessionSettings(options.settings,false);
      const socket=options.createConnection(origin,options);
      this.#transport=bindDuplex(socket,false,settings);
      this.#id=this.#transport.id;
      this.#transport.attach(this);
      // The supplied transport uses the same host Connected notification
      // as TCP. Keep requests queued until h2 has written its preface.
      return;
    }
    if (options.rejectUnauthorized === false) throw failure("EACCES");
    void this.#open(options,packSessionSettings(options.settings,false)).catch(error => this.destroy(error));
  }
  async #open(options: Options, settings: string) {
    const tls = this.origin.protocol === "https:";
    const host = this.origin.hostname.replace(/^\[|\]$/g, "");
    const origin = this.origin.protocol + "//" + authority(this.origin);
    const unsupported = !!this.origin.username || !!this.origin.password;
    const port = Number(this.origin.port || (tls ? 443 : 80));
    const servername = tls ? options.servername || host : null;
    const managed = rpc("h2_origin", origin, servername, unsupported);
    const ip = host === "localhost" ? "127.0.0.1" : isIP(host) ? host : (await dns.lookup(host)).address;
    if (this.destroyed) return;
    this.#id = rpc("connect", ip, port, servername, tls, true, managed ? {origin,settings} : {settings});
    sockets.set(this.#id, this);
  }
  hostConnected() {
    this[kTimeout]?.refresh();
    this.connecting = false;
    this.#control.connected();
    for (const [stream, args] of this.#queue) this.submit(stream,...args);
    this.#queue.clear();
    this.emit("connect", this, this.socket);
  }
  hostResponse([id, result]: [number, Result|SessionUpdate|{uploadComplete:true}|{cancelled:true}|{promised:Headers;sensitive?:string[];parent?:number}]) {
    this[kTimeout]?.refresh();
    if ("localSettings" in result || "remoteSettings" in result || "settingsError" in result || "ping" in result || "pong" in result) {
      this.#control.receive(result);
      return;
    }
    if("promised" in result) {
      const stream=new ClientStream(this,result.promised,false,true,-id);
      const parent=result.parent;
      this.#pending.set(id,stream);
      stream.once("close",()=>{
        // Normal delivery already removed this key. An early local close
        // only abandons this push, never its parent's deferred upload.
        if(!this.#pending.delete(id)) return;
        if(parent!==undefined && this.#pending.has(parent) && !this.destroyed && this.#id!==undefined) {
          try { rpc("h2_request",this.#id,{id:parent,finish:true,cancelPush:-id}); }
          catch { /* A closed or revoked session owns the remaining reads. */ }
        }
        this.#finish();
      });
      const headers=receivedFields(result.promised,result.sensitive);
      if(onClientStreamCreatedChannel.hasSubscribers) onClientStreamCreatedChannel.publish({stream,headers});
      if(onClientStreamStartChannel.hasSubscribers) onClientStreamStartChannel.publish({stream,headers});
      stream.end();
      this.emit("stream",stream,headers,4);
      return;
    }
    const stream = this.#pending.get(id);
    if ("cancelled" in result) {
      this.#pending.delete(id);
      if(stream && !stream.destroyed) {
        // Both remote CANCEL and an abandoned push close without an error.
        stream.rstCode=constants.NGHTTP2_CANCEL;
        stream.destroy();
      }
    } else if ("uploadComplete" in result) {
      this.#pending.delete(id);
    } else {
      if ("trailers" in result && result.pendingUpload) {
        if(stream) this.#responseEnded.add(stream);
      } else if ("trailers" in result || "error" in result) {
        this.#pending.delete(id);
      }
      stream?.deliver(result);
    }
    this.#finish();
  }
  hostClosed(reason: string) {
    this.#id = undefined;
    // close() drains outstanding streams. Revocation must interrupt that drain.
    if (reason?.startsWith("EACCES:")) this.destroy(failure("EACCES"));
    else this.destroy(reason && !this.closed ? new Error(reason) : undefined);
  }
  request(input: Input = {}, options: {endStream?: boolean;waitForTrailers?:boolean;signal?:AbortSignal} = {}) {
    const checkRequest=()=>{
      if (this.destroyed) throw failure("ERR_HTTP2_INVALID_SESSION");
      if (this.closed) throw Object.assign(new Error("New streams cannot be created after receiving a GOAWAY"),{code:"ERR_HTTP2_GOAWAY_SESSION"});
      if (this.#pending.size >= 16) throw failure("ERR_HTTP2_OUT_OF_STREAMS");
    };
    checkRequest();
    const {signal}=options;
    const invalidSignal=()=>Object.assign(
      new TypeError('The "options.signal" property must be an instance of AbortSignal. Received '+received(signal)),{code:"ERR_INVALID_ARG_TYPE"});
    if(signal && (typeof signal!=="object" || typeof signal.addEventListener!=="function" ||
      typeof signal.removeEventListener!=="function" || typeof signal.aborted!=="boolean")) throw invalidSignal();
    const headers=requestFields(input,this.origin);
    validateFields(headers,"request",this.strict);
    const method=String(pseudoValue(headers,":method") ?? "GET");
    const protocol=pseudoValue(headers,":protocol");
    if(protocol!==undefined && (method!=="CONNECT" || !/^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/.test(String(protocol)))) {
      throw failure("ERR_HTTP2_INVALID_PSEUDOHEADER");
    }
    const {waitForTrailers,endStream}=options;
    const end=endStream ?? ["GET", "HEAD", "DELETE"].includes(method);
    const defer=!end && (protocol!==undefined || expectsContinue(headers));
    checkRequest();
    this[kTimeout]?.refresh();
    let removeAbort:(()=>void)|undefined;
    let abortStream:(()=>void)|undefined;
    let aborted=false;
    let abortError:Error|undefined;
    let candidate:ClientStream | undefined;
    try {
      if(signal) {
        const initial=signal.aborted;
        if(typeof initial!=="boolean") throw invalidSignal();
        aborted=initial;
        if(!aborted) removeAbort=resistAbort(signal,()=>{
          aborted=true;
          abortStream?.();
        });
        if(!aborted) {
          const cancelled=signal.aborted;
          if(typeof cancelled!=="boolean") throw invalidSignal();
          aborted=aborted || cancelled;
        }
        if(aborted) abortError=Object.assign(new Error("The operation was aborted",{cause:signal.reason}),
          {code:"ABORT_ERR",name:"AbortError"});
      }
      checkRequest();
      const id=this.#streamId;
      this.#streamId+=2;
      candidate=new ClientStream(this,headers,!!waitForTrailers,false,id);
      if(signal && aborted && !abortError) abortError=Object.assign(new Error("The operation was aborted",{cause:signal.reason}),
        {code:"ABORT_ERR",name:"AbortError"});
      checkRequest();
      this.#pending.set(candidate.id,candidate);
    } catch(error) {
      try { removeAbort?.(); } catch { /* Preserve the setup error. */ }
      candidate?.destroy();
      throw error;
    }
    const stream=candidate;
    stream.once("close", () => {
      // After a remote half-close, normal Duplex auto-destruction can
      // precede the native write acknowledgement. Let it finish draining.
      if(!resetCodes.has(stream) && this.#responseEnded.has(stream) && stream.readableEnded && stream.writableFinished) return;
      if(this.#admitted.delete(stream) && this.#pending.has(stream.id) && !this.destroyed && this.#id!==undefined) {
        // A stream can close before SETTINGS or before its deferred body.
        // Only an admitted stream can receive this terminal continuation.
        try {
          rpc("h2_request",this.#id,{id:stream.id,finish:true,cancel:true,rstCode:resetCodes.get(stream)});
          // Keep the permit in the drain set until the native actor has
          // submitted the reset. Session.close() must not preempt it.
          return;
        } catch { /* An already revoked or closed transport owns teardown. */ }
      }
      this.#pending.delete(stream.id);
      this.#queue.delete(stream);
      this.#finish();
    });
    if(signal) {
      abortStream=()=>{
        if(stream.destroyed) return;
        stream.rstCode=constants.NGHTTP2_CANCEL;
        stream.destroy(abortError ?? Object.assign(new Error("The operation was aborted",{cause:signal.reason}),
          {code:"ABORT_ERR",name:"AbortError"}));
      };
      if(removeAbort) stream.once("close",()=>{
        try { removeAbort?.(); } catch { /* A custom remover cannot prevent close. */ }
      });
      if(aborted) abortStream();
    }
    if(onClientStreamCreatedChannel.hasSubscribers) onClientStreamCreatedChannel.publish({stream,headers});
    if(stream.destroyed) return stream;
    if (end) {
      stream.endStream=true;
      stream.end();
    } else if(defer) {
      // Extended CONNECT can wait for a 2xx before providing its body.
      this.submit(stream,undefined);
    }
    return stream;
  }
  submit(stream: ClientStream, body: string|undefined,trailers?:Pair[]) {
    if (this.destroyed || stream.destroyed) return;
    if (this.connecting) { this.#queue.set(stream,[body,trailers]); return; }
    const {headers, id} = stream;
    if(!this.#pending.has(id)) return;
    const path = String(pseudoValue(headers,":path") ?? "/");
    const pairs=ordinaryPairs(headers);
    try {
      if (!path.startsWith("/")) {
        throw failure("ERR_HTTP2_INVALID_PSEUDOHEADER");
      }
      if(stream.deferred) {
        rpc("h2_request",this.#id,{id,finish:true,body,trailers});
        stream[reportBody]();
        return;
      }
      stream.deferred=body===undefined;
      const method=String(pseudoValue(headers,":method") ?? "GET");
      const protocol=pseudoValue(headers,":protocol");
      const scheme=pseudoValue(headers,":scheme");
      const extended=protocol!==undefined;
      if(extended && (method!=="CONNECT" || (scheme!=="http" && scheme!=="https") || path.includes("#"))) {
        throw failure("ERR_HTTP2_INVALID_PSEUDOHEADER");
      }
      // The native stream is already connected to the authorized endpoint.
      // :authority is message metadata and never selects a transport.
      const target=String(pseudoValue(headers,":authority") ?? (extended ? headers.host : undefined) ?? authority(this.origin));
      if(!target || /[\s\\/?#@]/.test(target)) throw failure("ERR_HTTP2_INVALID_PSEUDOHEADER");
      const prefix=extended ? scheme+":" : this.origin.protocol;
      const url=method==="CONNECT" && !extended ? target : prefix+"//"+target+path;
      rpc("h2_request",this.#id,{id,url,method,scheme,protocol:extended ? String(protocol) : undefined,
        endStream:stream.endStream,order:wireOrder(headers),headers:markPairs(headers,pairs),
        body,trailers,deferred:stream.deferred});
      this.#admitted.add(stream);
      if(body===undefined) {
        stream[kTimeout]?.refresh();
        this[kTimeout]?.refresh();
      }
      if(onClientStreamStartChannel.hasSubscribers) onClientStreamStartChannel.publish({stream,headers});
      if(body!==undefined) stream[reportBody]();
    } catch (error) {
      stream.destroy(error instanceof Error ? error : new Error(String(error)));
    }
  }
  close(callback?: () => void) {
    if (this.closed || this.destroyed) return;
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
    clearIdleTimeout(this);
    this.#control.cancel();
    if(this.#transport) this.#transport.release(force);
    else if (this.#id !== undefined) {
      sockets.delete(this.#id);
      rpc("command", this.#id, "close");
    }
    for (const stream of this.#pending.values()) {
      if(stream.destroyed) continue;
      clearIdleTimeout(stream);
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

Object.defineProperty(connect,promisify.custom,{
  enumerable:false,
  configurable:false,
  writable:false,
  value:function(authority:URL|string,options?:Options){
    return new Promise<ClientSession>((resolve,reject)=>{
      const session=connect(authority,options);
      const onConnect=()=>{session.removeListener("error",onError);resolve(session);};
      const onError=(error:Error)=>{session.removeListener("connect",onConnect);reject(error);};
      session.once("connect",onConnect);
      session.once("error",onError);
    });
  },
});

type Handler = (req: Http2ServerRequest, res: Http2ServerResponse) => void;
function server(tls: boolean, options: Options | Handler = {}, listener?: Handler) {
  if (typeof options === "function") { listener = options; options = {}; }
  if (options.key || options.cert) throw failure("EACCES");
  const instance = Object.assign(new Server(), {
    _tls: tls, _http2: true, _h2Settings:packSessionSettings(options.settings,true),
    strictSingleValueFields:options.strictSingleValueFields!==false, dispatch, _disconnected: disconnected,
    _http2Control: receiveControl,
    _session(this:Server, id:number, socket:import("node:net").Socket) {
      const session = sessionFor(this,id,socket);
      if (!session.destroyed) session.emit("connect",session,socket);
    },
  });
  setServerLimits(instance,options);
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

export function performServerHandshake(socket:Transport, options:Options={}) {
  const {settings, strictSingleValueFields, maxOutstandingPings, maxOutstandingSettings} = options;
  const sessionOptions: Options = {};
  if (maxOutstandingPings !== undefined) sessionOptions.maxOutstandingPings = maxOutstandingPings;
  if (maxOutstandingSettings !== undefined) sessionOptions.maxOutstandingSettings = maxOutstandingSettings;
  if (settings !== undefined) sessionOptions.settings = settings;
  if (strictSingleValueFields !== undefined) sessionOptions.strictSingleValueFields = strictSingleValueFields;
  return acceptDuplex(server(!!socket.encrypted, sessionOptions),socket);
}
function acceptDuplex(instance:Server & {_h2Settings:string},socket:Transport) {
  const transport=bindDuplex(socket,true,instance._h2Settings);
  const {id}=transport;
  servers.set(id,instance);
  const session=sessionFor(instance,id,transport.view as import("node:net").Socket,false);
  const owner=Object.assign(session,{
    close(callback?:()=>void) {
      if(session.closed || session.destroyed) return;
      if(callback) session.once("close",callback);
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
