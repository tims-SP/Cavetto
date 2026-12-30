// Spec: docs/specs/node-compat.md
// Keep the HTTP/1 host adapter private. HTTP/2 users operate on one stream,
// even when several requests share the same underlying TCP connection.
import {Duplex, Readable, Stream, type ReadableOptions} from "node:stream";
import {channel} from "./diagnostics.ts";
import {constants, SessionControl, sessionLimits, type SessionLimits, type Settings, type SettingsCallback, type SessionUpdate} from "./http2-settings.ts";
import type {PingCallback} from "./http2-ping.ts";
import {trackStream} from "./http2-diagnostics.ts";
import type {Socket} from "node:net";
import {Socket as NetSocket} from "./net.cjs";
import {validateHeaderName, validateHeaderValue, type IncomingMessage, type ServerResponse, type Server} from "node:http";
import {rpc} from "./bridge.cjs";
import {kTimeout} from "./timer-key.ts";
import {setIdleTimeout,clearIdleTimeout} from "./http2-timeout.ts";
import {fileMethods, type FileMethods} from "./http2-file.ts";
import {received} from "./argument-errors.ts";
import {inspect} from "node:util";
import {snapshot,pseudoValue,rawFields,validateFields,outgoing,receivedFields,markPairs,type Fields,type SentFields,type Input,type Pair} from "./http2-headers.ts";

type Value = string | number | string[];
type HeaderPair = [string,Value];
type HeaderList = Value[] | HeaderPair[];
function pairs(headers:HeaderList):headers is HeaderPair[] {
  return headers.length>0 && Array.isArray(headers[0]);
}
type Done = (error?: Error | null) => void;
type PushCallback = (err:Error|null,response?:Http2ServerResponse)=>void;
type Message = {endAfterHeaders:boolean;order?:string[]; sensitive?:string[]; pushed?:PushCallback; connection:number; streamId:number; method:string; url:string; encrypted:boolean; authority?:string; protocol?:string; scheme?:string};
type ResponseOptions = {waitForTrailers?:boolean; sendDate?:boolean; endStream?:boolean};
type Http2Stream = Duplex & FileMethods & {
  id:number;
  priority:typeof priority;
  session:ServerSession;
  respond(headers:Input|SentFields, options?:ResponseOptions):void;
  endAfterHeaders:boolean;
  readonly headRequest:boolean;
  readonly aborted:boolean;
  sentHeaders?:SentFields;
  sentInfoHeaders?:Fields[];
  readonly sentTrailers?:Fields;
  sendTrailers(headers:Fields):void;
  additionalHeaders(fields:Fields):void;
  readonly pushAllowed:boolean;
  pushStream(fields:Fields,callback:(err:Error|null,stream?:Http2Stream)=>void):void;
  pushResponse(fields:Fields,cb:PushCallback):void;
  [kTimeout]:ReturnType<typeof setTimeout>|undefined;
  setTimeout(ms:number, callback?:()=>void):Http2Stream;
  close(code?:number, callback?:()=>void):void;
  socket:Socket;
  headersSent:boolean;
  rstCode?:number;
  closedByUser?:boolean;
};

let warnedPriority=false;
export function priority() {
  if(warnedPriority) return;
  warnedPriority=true;
  process.emitWarning("http2Stream.priority is longer supported after priority signalling was deprecated in RFC 9113",
    "DeprecationWarning","DEP0194");
}

function error(code:string, message:string, Kind:ErrorConstructor = Error) {
  return Object.assign(new Kind(message),{code});
}
function string(name:string, value:unknown): asserts value is string {
  if (typeof value !== "string") throw error("ERR_INVALID_ARG_TYPE",
    'The "' + name + '" argument must be of type string. Received ' + received(value),TypeError);
}
function headerObject(name:string, value:unknown) {
  if(!value || typeof value!=="object" || Array.isArray(value))
    throw error("ERR_INVALID_ARG_TYPE",'The "'+name+'" argument must be of type object. Received '+received(value),TypeError);
}
function invalidArgument(name:string, value:unknown, reason="is invalid"):never {
  const text=inspect(value);
  const shown=text.length>128 ? text.slice(0,128)+"..." : text;
  throw error("ERR_INVALID_ARG_VALUE","The argument '"+name+"' "+reason+". Received "+shown,TypeError);
}

function linkHeader(value:Value|undefined) {
  const format='must be an array or string of format "</styles.css>; rel=preload; as=style"';
  if(typeof value!=="string" && !Array.isArray(value)) invalidArgument("hints",value,format);
  const items=Array.isArray(value) ? value : [value];
  let result="";
  for(let i=0,length=items.length;i<length;i++) {
    const link=items[i];
    if(typeof link!=="string" || !/^<[^>\r\n]*>(?:\s*;\s*(?:[^;"\s]+|[^;"\s]+="[^;"\s]*"))*$/.test(link))
      invalidArgument("hints",link,format);
    result+=(i ? ", " : "")+link;
  }
  return result;
}

export function validateStreamClose(code:number, callback:unknown) {
  if(typeof code!=="number") throw error("ERR_INVALID_ARG_TYPE",
    'The "code" argument must be of type number. Received '+received(code),TypeError);
  if(!Number.isInteger(code) || code<0 || code>0xffffffff) {
    const range=Number.isInteger(code) ? ">= 0 && <= 4294967295" : "an integer";
    throw error("ERR_OUT_OF_RANGE",'The value of "code" is out of range. It must be '+range+'. Received '+code,RangeError);
  }
  if(callback!==undefined && typeof callback!=="function") throw error("ERR_INVALID_ARG_TYPE",
    'The "callback" argument must be of type function. Received '+received(callback),TypeError);
}
function field(name:string, value:Value) {
  string("name",name);
  name=name.trim().toLowerCase();
  if(name.startsWith(":")) throw error("ERR_HTTP2_PSEUDOHEADER_NOT_ALLOWED","Cannot set HTTP/2 pseudo-headers",TypeError);
  validateHeaderName(name);
  if(value == null) throw error("ERR_HTTP2_INVALID_HEADER_VALUE",
    'Invalid value "' + String(value) + '" for header "' + name + '"',TypeError);
  for (const item of Array.isArray(value) ? value : [value]) validateHeaderValue(name,String(item));
  return name;
}

const serverLimits = new WeakMap<Server, Required<SessionLimits>>();
export function setServerLimits(server:Server, options:SessionLimits) {
  serverLimits.set(server, sessionLimits(options));
}

const peerPush = Symbol("peerPush");
class ServerSession extends Stream {
  [kTimeout]:ReturnType<typeof setTimeout>|undefined;
  readonly type=0;
  #control:SessionControl;
  ping(payload:ArrayBufferView|PingCallback|undefined, callback?:PingCallback) {
    return this.#control.pings.ping(payload, callback);
  }
  settings(settings:Settings, callback?:SettingsCallback) { this.#control.request(settings, callback); }
  setLocalWindowSize(size:number) { this.#control.setWindow(size); }
  get localSettings() { return this.#control.local; }
  get remoteSettings() { return this.#control.remote; }
  get [peerPush]() { return this.#control.pushEnabled; }
  get pendingSettingsAck() { return this.#control.pending; }
  cancelControl() { this.#control.cancel(); }
  hostControl(update: SessionUpdate) { this[kTimeout]?.refresh(); this.#control.receive(update); }
  readonly connecting=false;
  closed=false;
  destroyed=false;
  get encrypted() { return !!(this.socket as Socket & {encrypted?:boolean}).encrypted; }
  get alpnProtocol() { return this.encrypted ? "h2" : "h2c"; }
  constructor(readonly socket:Socket,readonly connection:number,readonly supplied=false, limits?:SessionLimits) {
    super();
    this.#control = new SessionControl(this, (name, value) => {
      rpc("h2_update", this.connection, this.supplied ? "supplied" : "server", name, value);
      this[kTimeout]?.refresh();
    }, limits);
  }
  close(callback?:()=>void) {
    if(this.closed || this.destroyed) return;
    if(callback) this.once("close",callback);
    this.closed=true;
    rpc("http_end_connection",this.connection);
  }
  destroy(reason?:Error) {
    if(this.destroyed) return;
    this.destroyed=this.closed=true;
    this.#control.cancel();
    clearIdleTimeout(this);
    rpc("http_destroy_connection",this.connection);
    if(reason) process.nextTick(()=>this.emit("error",reason));
  }
  setTimeout(ms:number,cb?:()=>void) { return setIdleTimeout(this,ms,cb); }
}
const sessions=new WeakMap<Server,Map<number,ServerSession>>();
export function receiveControl(this:Server,connection:number,update:SessionUpdate) {
  sessions.get(this)?.get(connection)?.hostControl(update);
}
export function disconnected(this:Server,connection:number) {
  const active=sessions.get(this);
  const session=active?.get(connection);
  if(session) {
    session.closed=session.destroyed=true;
    session.cancelControl();
    clearIdleTimeout(session);
    active?.delete(connection);
    session.emit("close");
  }
}
export function sessionFor(server:Server,connection:number,socket:Socket,announce=true) {
  let active=sessions.get(server);
  if(!active) { active=new Map(); sessions.set(server,active); }
  let session=active.get(connection);
  if(!session) {
    session=new ServerSession(socket,connection,!announce,serverLimits.get(server));
    active.set(connection,session);
    if(announce) server.emit("session",session);
  }
  return session;
}
const mapped=new Set(["on","once","off","emit","addListener","removeListener","destroy","destroyed","end","readable","writable"]);
function allowSocketAccess(key:PropertyKey) {
  if(["read","write","pause","resume"].includes(String(key)))
    throw error("ERR_HTTP2_NO_SOCKET_MANIPULATION","HTTP/2 sockets should not be directly manipulated (e.g. read and written)");
}

const requests=new WeakMap<Http2Stream,Http2ServerRequest>();
function socketFor(stream:Http2Stream, socket:Socket) {
  // Expose connection metadata, but route events and destruction to one stream.
  return new Proxy(socket,{
    getPrototypeOf:()=>NetSocket.prototype,
    get(target,key) {
      allowSocketAccess(key);
      if(key==="connecting") return false;
      if(key==="readable") return !stream.destroyed && (requests.get(stream)?.readable ?? stream.readable);
      if(key==="address") return ()=>({address:target.localAddress,family:target.localFamily,port:target.localPort});
      if(key==="destroy" && stream.writableEnded) return ()=>stream.socket;
      const owner=key==="setTimeout" ? stream.session : mapped.has(String(key)) ? stream : target;
      const value=Reflect.get(owner,key);
      return typeof value==="function"?value.bind(owner):value;
    },
    set(target,key,value) {
      allowSocketAccess(key);
      const owner=key==="setTimeout" ? stream.session : mapped.has(String(key)) ? stream : target;
      return Reflect.set(owner,key,value);
    }
  });
}

// Compatibility requests consume the transport's error event. Only direct
// HTTP/2 stream listeners receive the original transport error.
function onCompatibilityError() {}
function onRequestData(this:Http2Stream,chunk:Buffer) {
  const request=requests.get(this);
  if(request && !request.destroyed && !request.push(chunk)) this.pause();
}

export class Http2ServerRequest extends Readable {
  #stream:Http2Stream;
  #headers:Fields;
  #rawHeaders:string[];
  #trailers:Fields = Object.create(null);
  #rawTrailers:string[] = [];
  #closed = false;
  #reading = false;
  #aborted = false;
  get httpVersion() { return "2.0"; }
  get httpVersionMajor() { return 2; }
  get httpVersionMinor() { return 0; }
  get headers() { return this.#headers; }
  get rawHeaders() { return this.#rawHeaders; }
  get trailers() { return this.#trailers; }
  get rawTrailers() { return this.#rawTrailers; }
  get stream() { return this.#stream; }
  get complete() { return this.#aborted || this.readableEnded || this.#closed || this.stream.destroyed; }
  get aborted() { return this.#aborted; }
  constructor(stream:Http2Stream, headers:Fields, options:ReadableOptions = {}, rawHeaders:string[] = []) {
    super({autoDestroy:false,...options});
    this.#stream=stream;
    this.#headers=headers;
    this.#rawHeaders=rawHeaders;
    requests.set(stream,this);
    const timeout=()=>this.emit("timeout");
    const trailers=(headers:Fields,_flags:number,raw?:string[])=>{
      Object.assign(this.trailers,headers);
      if(raw) this.rawTrailers.push(...raw);
      else for (const [key,value] of Object.entries(headers)) {
        for(const item of Array.isArray(value) ? value : [value]) this.rawTrailers.push(key,String(item));
      }
    };
    const end=()=>{ if(!this.destroyed) this.push(null); };
    const aborted=()=>{
      this.#aborted=true;
      this.emit("aborted");
    };
    // The host Duplex closes after both halves finish. Drain an untouched
    // upload once its response has finished so unread data cannot pin it.
    const finish=()=>{
      if(this.destroyed) stream.resume();
      else if(!this.#reading) this.resume();
    };
    stream.on("timeout",timeout);
    stream.on("error",onCompatibilityError);
    stream.once("trailers",trailers);
    stream.once("end",end);
    stream.once("aborted",aborted);
    stream.once("finish",finish);
    this.on("pause",()=>{ if(!this.#closed) stream.pause(); });
    this.on("resume",()=>{ if(!this.#closed) stream.resume(); });
    this.once("close",()=>{ if(!this.#closed) stream.resume(); });
    stream.once("close",()=>{
      this.#closed=true;
      requests.delete(stream);
      stream.off("timeout",timeout);
      stream.off("data",onRequestData);
      stream.off("trailers",trailers);
      stream.off("end",end);
      stream.off("aborted",aborted);
      stream.off("finish",finish);
      if(this.destroyed) return;
      this.push(null);
      if(!this.#reading) this.resume();
      this.emit("close");
    });
  }
  override _read() {
    if(this.#closed) return;
    const stream=this.stream;
    if(this.#reading) {
      process.nextTick(()=>{ if(!this.#closed) stream.resume(); });
      return;
    }
    this.#reading=true;
    stream.on("data",onRequestData);
  }
  get socket() { return this.stream.socket; }
  get connection() { return this.socket; }
  get method() { return String(this.headers[":method"]); }
  set method(value:string) {
    string("method",value);
    if(!value.trim()) throw error("ERR_INVALID_ARG_VALUE","The argument 'method' is invalid. Received '"+value+"'",TypeError);
    this.headers[":method"]=value;
  }
  get scheme() { return this.headers[":scheme"]; }
  get authority() { return this.headers[":authority"] ?? this.headers.host; }
  get url() { return String(this.headers[":path"]); }
  set url(value:string) { this.headers[":path"]=value; }
  setTimeout(ms:number, cb?:()=>void) { if(!this.stream.closed) this.stream.setTimeout(ms,cb); return this; }
}

let warned=false, warnedConnection=false;
function warnStatus() {
  if(warned) return;
  warned=true;
  process.emitWarning("Status message is not supported by HTTP/2 (RFC7540 8.1.2.4)","UnsupportedWarning");
}

export class Http2ServerResponse extends Stream {
  #status=200;
  #fields:SentFields = Object.create(null);
  #trailers:Fields = Object.create(null);
  #closed=false;
  #sendDate=true;
  #ending=false;
  #headRequest=false;
  #close:()=>void;
  #stream:Http2Stream;
  get finished() { return this.#ending; }
  get stream() { return this.#stream; }
  get sendDate() { return this.#sendDate; }
  set sendDate(value:boolean) { this.#sendDate=!!value; }
  get writableCorked() { return this.stream.writableCorked; }
  get writableHighWaterMark() { return this.stream.writableHighWaterMark; }
  get writableObjectMode() { return this.stream.writableObjectMode; }
  get writableLength() { return this.stream.writableLength; }
  get writableNeedDrain() { return this.stream.writableNeedDrain; }
  req?:Http2ServerRequest|null;
  constructor(stream:Http2Stream) {
    super();
    this.#stream=stream;
    const request=requests.get(stream);
    if(request) this.req=request;
    else stream.on("error",onCompatibilityError);
    const timeout=()=>this.emit("timeout");
    const drain=()=>this.emit("drain");
    const sendTrailers=()=>{
      if(!stream.sentTrailers && !stream.destroyed && !stream.closedByUser) stream.sendTrailers(this.#trailers);
    };
    stream.on("timeout",timeout);
    stream.on("drain",drain);
    stream.on("wantTrailers",sendTrailers);
    // The writable half can finish while the request is still arriving.
    // Keep the socket and proxy events until the HTTP/2 stream closes.
    // HEAD can close its writable half before response.end() runs.
    // Match the request recorded by end() and notify exactly once.
    this.#close=()=>{
      if(this.#closed || this.#headRequest!==stream.headRequest) return;
      this.#closed=true;
      stream.off("close",this.#close);
      stream.off("timeout",timeout);
      stream.off("drain",drain);
      stream.off("wantTrailers",sendTrailers);
      this.emit("finish");
      this.emit("close");
    };
    stream.once("close",this.#close);
  }
  get writableEnded() { return this.finished; }
  get writableFinished() { return this.stream.writableFinished; }
  get writable() { return this.stream.writable; }
  get destroyed() { return this.stream.destroyed; }
  get socket() { return this.#closed ? undefined : this.stream.socket; }
  get connection() { return this.socket; }
  get statusCode() { return this.#status; }
  set statusCode(value:number) {
    const status=Number(value)|0;
    if(status>=100 && status<200) throw error("ERR_HTTP2_INFO_STATUS_NOT_ALLOWED","Informational status codes cannot be used",RangeError);
    if(status<200 || status>599) throw error("ERR_HTTP2_STATUS_INVALID","Invalid status code: "+status,RangeError);
    this.#status=status;
  }
  get statusMessage() { warnStatus(); return ""; }
  set statusMessage(_value:string) { warnStatus(); }
  get headersSent() { return this.stream.headersSent; }
  get _header() { return this.headersSent; }
  #check() {
    if(this.headersSent) throw error("ERR_HTTP2_HEADERS_SENT","Response has already been initiated.");
  }
  getHeader(name:string) { string("name",name); return this.#fields[name.trim().toLowerCase()]; }
  hasHeader(name:string) { return this.getHeader(name)!==undefined; }
  getHeaderNames() { return Object.keys(this.#fields); }
  getHeaders():SentFields { return Object.assign(Object.create(null),this.#fields); }
  #store(name:string,value:Value,append=false) {
    const key=field(name,value);
    if(key==="connection" && value!=="trailers") {
      if(!warnedConnection) {
        warnedConnection=true;
        process.emitWarning("The provided connection header is not valid, the value will be dropped from the header and will never be in use.","UnsupportedWarning");
      }
      return;
    }
    const current=this.#fields[key];
    if(!append || !current) {
      this.#fields[key]=value;
      return;
    }
    // Preserve the array already returned by getHeader() and the original
    // scalar types. Only the wire encoder converts header values to strings.
    const list=Array.isArray(current) ? current : (this.#fields[key]=[current]);
    if(Array.isArray(value)) {
      for(let i=0,length=value.length;i<length;i++) list.push(value[i]!);
    } else list.push(value);
  }
  setHeader(name:string,value:Value) {
    string("name",name);
    this.#check();
    this.#store(name,value);
  }
  appendHeader(name:string,value:Value) {
    string("name",name);
    this.#check();
    this.#store(name,value,true);
  }
  removeHeader(name:string) {
    string("name",name);
    this.#check();
    const key=name.trim().toLowerCase();
    if(key==="date") {
      this.sendDate=false;
      return;
    }
    delete this.#fields[key];
  }
  setTrailer(name:string,value:Value) { this.#trailers[field(name,value)]=value; }
  addTrailers(fields:Fields) { for(const key of Object.keys(fields)) this.setTrailer(key,fields[key]!); }
  writeHead(status:number, message?:string|Fields|HeaderList, headers?:Fields|HeaderList) {
    if(this.#closed || this.destroyed || this.stream.closed || this.stream.closedByUser) return this;
    this.#check();
    if(typeof message==="string") warnStatus();
    if(headers===undefined && typeof message==="object") headers=message;
    if(Array.isArray(headers)) {
      // Remove all earlier spellings before appending any value. A malformed
      // later pair must not obscure the removals already made by this pass.
      if(pairs(headers)) {
        for(let i=0;i<headers.length;i++) this.removeHeader(headers[i]![0]);
      } else {
        for(let i=0;i<headers.length;i+=2) {
          const name=headers[i];
          string("name",name);
          this.removeHeader(name);
        }
      }
      if(pairs(headers)) {
        for(let i=0;i<headers.length;i++) {
          const pair=headers[i]!;
          this.#store(pair[0],pair[1],true);
        }
      } else {
        if(headers.length%2) invalidArgument("headers",headers);
        for(let i=0;i<headers.length;i+=2) {
          const name=headers[i];
          string("name",name);
          this.#store(name,headers[i+1]!,true);
        }
      }
    } else if(typeof headers==="object") {
      for(const key of Object.keys(headers)) this.#store(key,headers[key]!);
    }
    // writeHead delegates status validation to respond() after all headers.
    this.#status=status;
    this.#fields[":status"]=status;
    this.stream.respond(this.#fields,{endStream:this.#ending,waitForTrailers:true,sendDate:this.sendDate});
    return this;
  }
  writeInformation(status:number,headers?:Fields|null) {
    if(typeof status!=="number" || status<100 || status>199 || status===101)
      throw error("ERR_HTTP2_STATUS_INVALID","Invalid status code: "+status,RangeError);
    if(this.headersSent || this.#closed) return false;
    const fields:Fields=Object.create(null);
    if(headers!=null) {
      headerObject("headers",headers);
      for(const key of Object.keys(headers)) fields[key]=headers[key]!;
    }
    // Keep the supplied names in sentInfoHeaders. Only this argument
    // selects the informational status, even if headers contains :status.
    fields[":status"]=status;
    this.stream.additionalHeaders(fields);
    return true;
  }
  createPushResponse(headers:Fields,cb:PushCallback) {
    if(typeof cb!=="function") throw error("ERR_INVALID_ARG_TYPE",
      'The "callback" argument must be of type function. Received '+received(cb),TypeError);
    if(this.#closed || this.destroyed || this.stream.closedByUser) {
      process.nextTick(cb,error("ERR_HTTP2_INVALID_STREAM","The stream has been destroyed"));
      return;
    }
    this.stream.pushResponse(headers,cb);
  }
  writeContinue() { return this.writeInformation(100); }
  writeEarlyHints(hints:Fields) {
    headerObject("hints",hints);
    const link=linkHeader(hints.link);
    const fields:Fields=Object.create(null);
    for(const key of Object.keys(hints)) {
      if(key==="link") continue;
      const value=hints[key]!;
      fields[field(key,value)]=value;
    }
    if(!link) return false;
    fields.Link=link;
    return this.writeInformation(103,fields);
  }
  flushHeaders() { if(!this.#closed && !this.headersSent) this.writeHead(this.statusCode); }
  write(chunk:Uint8Array|string, encoding?:BufferEncoding|Done, cb?:Done) {
    if(typeof encoding==="function") {cb=encoding;encoding=undefined;}
    if(this.#ending || this.#closed || this.stream.closedByUser) {
      const cause=this.#ending ? error("ERR_STREAM_WRITE_AFTER_END","write after end")
        : error("ERR_HTTP2_INVALID_STREAM","The stream has been destroyed");
      if(typeof cb==="function") process.nextTick(cb,cause);
      this.destroy(cause);
      return false;
    }
    if(this.destroyed) return false;
    this.flushHeaders();
    return this.stream.write(chunk,encoding ?? "utf8",cb);
  }
  end(chunk?:Uint8Array|string|Done, encoding?:BufferEncoding|Done, cb?:Done) {
    if(typeof chunk==="function") {cb=chunk;chunk=undefined;}
    if(typeof encoding==="function") {cb=encoding;encoding=undefined;}
    if((this.#closed || this.#ending) && this.#headRequest===this.stream.headRequest) {
      if(typeof cb==="function") process.nextTick(cb);
      return this;
    }
    // An empty end() can finish in the initial header block. A final
    // payload still needs a writable stream after the headers are sent.
    if(chunk!=null) this.write(chunk,encoding);
    this.#headRequest=this.stream.headRequest;
    this.#ending=true;
    if(typeof cb==="function") {
      if(this.stream.writableEnded) this.once("finish",cb);
      else this.stream.once("finish",cb);
    }
    this.flushHeaders();
    if(this.#closed || this.destroyed) this.#close();
    else if(!this.stream.writableEnded) this.stream.end();
    return this;
  }
  destroy(error?:Error) {
    if(!this.destroyed) {
      this.stream.rstCode=error?2:0;
      this.stream.destroy(error);
    }
    return this;
  }
  setTimeout(ms:number, cb?:()=>void) { if(!this.stream.closed) this.stream.setTimeout(ms,cb); }
  cork() { this.stream.cork(); }
  uncork() { this.stream.uncork(); }
}

class ServerHttp2Stream extends Duplex {}
Object.defineProperty(ServerHttp2Stream,"name",{value:"ServerHttp2Stream"});

const serverStreamCreated=channel("http2.server.stream.created");
const serverStreamStart=channel("http2.server.stream.start");
const serverStreamFinish=channel("http2.server.stream.finish");

export function dispatch(this:Server & {strictSingleValueFields?:boolean}, input:IncomingMessage, output:ServerResponse, meta:Message) {
  const pseudo:Fields = {":method":meta.method};
  const extended=meta.method==="CONNECT" && meta.protocol!==undefined;
  if((extended || !input.headers.host) && meta.authority) pseudo[":authority"]=meta.authority;
  if(meta.method!=="CONNECT" || extended) {
    pseudo[":scheme"]=meta.scheme ?? (meta.encrypted?"https":"http");
    pseudo[":path"]=meta.url;
  }
  if(extended && meta.protocol!==undefined) pseudo[":protocol"]=meta.protocol;
  const headers=Object.assign(receivedFields(pseudo,meta.sensitive),input.headers);
  const raw=rawFields(Object.entries(pseudo).flatMap(([key,value])=>[key,String(value)]).concat(input.rawHeaders),meta.order);
  let closingUpload:"drain"|"reset"|undefined;
  let aborted=false;
  function abortOpenWrite() {
    if(aborted || stream.writableEnded) return;
    aborted=true;
    stream.emit("aborted");
  }
  let waitForTrailers=false;
  let sentTrailers:Fields|undefined;
  let finishTrailers:(()=>void)|undefined;
  function releaseTrailers() {
    const finish=finishTrailers;
    finishTrailers=undefined;
    finish?.();
  }
  function resetOutput() {
    Object.assign(output,{_http2Reset:stream.rstCode});
    // Closing an incomplete input also aborts the slot without a reset code.
    // Submit the response reset first, after any in-flight DATA callback.
    const reset=()=>{
      output.destroy();
      if(!input.complete) input.destroy();
    };
    if(output.writableLength) {
      if(!input.complete) input.pause();
      output.write(Buffer.alloc(0),reset);
    } else reset();
  }
  const stream=new ServerHttp2Stream({
    read() { input.resume(); },
    write(chunk,encoding,done) {
      activity();
      // A supplied transport can wake the reader and writer in a single
      // host turn. Deliver drain after the reader's pending jobs.
      if(stream.session.supplied) {
        output.write(chunk,encoding,err=>setImmediate(done,err));
      } else output.write(chunk,encoding,done);
    },
    final(done) {
      process.nextTick(()=>{
        if(stream.destroyed) return done();
        if(closingUpload==="reset") {
          if(!output.destroyed) resetOutput();
          return done();
        }
        if(!waitForTrailers || stream.closedByUser) return output.end(done);
        // Writable enters _final only after the last DATA callback. Hold
        // the final callback until the trailer owner sends or closes.
        finishTrailers=()=>{
          if(stream.destroyed) done();
          else output.end(done);
        };
        if(!stream.emit("wantTrailers")) stream.sendTrailers({});
      });
    },
    destroy(err,done) {
      clearIdleTimeout(stream);
      releaseTrailers();
      stream.rstCode ??= err ? 2 : 0;
      abortOpenWrite();
      // end() marks the public stream ended before its deferred _final
      // submits http_end. Destruction cancels that tick's submission.
      if(!output.destroyed && !output.writableFinished && !output.writableEnded) {
        resetOutput();
      } else if(!input.complete && !(closingUpload==="drain" && stream.writableFinished)) {
        // http_end queues a final frame. An upload abort can overtake it.
        input.destroy();
      }
      done(err);
    },
  }) as Http2Stream;
  function activity() {
    if(stream.destroyed) return;
    stream[kTimeout]?.refresh();
    stream.session[kTimeout]?.refresh();
  }
  stream.id=meta.streamId;
  // A local PUSH_PROMISE has no incoming request header block. The host
  // creates its reply with the parent metadata, including the parent's EOF.
  stream.endAfterHeaders=!meta.pushed && meta.endAfterHeaders;
  stream.session=sessionFor(this,meta.connection,input.socket);
  activity();
  input.on("data",(chunk:Buffer)=>{
    if(closingUpload) return;
    activity();
    // A data listener can close the public stream during push().
    if(!stream.push(chunk) && !closingUpload) input.pause();
  });
  input.once("end",()=>{
    if(closingUpload) return;
    activity();
    if(!meta.pushed && input.rawTrailers.length) {
      const names=(input as IncomingMessage & {_sensitiveTrailers?:string[]})._sensitiveTrailers;
      const fields=receivedFields(Object.assign(Object.create(null),input.trailers),names);
      stream.emit("trailers",fields,constants.NGHTTP2_FLAG_END_HEADERS | constants.NGHTTP2_FLAG_END_STREAM,input.rawTrailers);
    }
    stream.push(null);
    if(!stream.readableLength) stream.read(0);
  });
  input.once("aborted",()=>{ if(closingUpload!=="reset") stream.destroy(); });
  output.once("error",(err)=>stream.destroy(err));
  output.once("close",()=>{
    if(closingUpload!=="reset" && !output.writableFinished && !stream.destroyed) stream.destroy();
  });
  Object.assign(stream.session.socket,{_server:this});
  stream.socket=socketFor(stream,stream.session.socket);
  // The public remoteSettings snapshot is mutable. Consult the negotiated
  // value for both the stream API and response.createPushResponse().
  const session = stream.session;
  const pushAllowed = () => !stream.destroyed && !stream.closed && !stream.closedByUser &&
    !session.closed && !session.destroyed && session[peerPush];
  Object.defineProperty(stream,"pushAllowed",{get:pushAllowed});
  stream.pushStream=(fields,callback)=>{
    if (!pushAllowed()) throw error("ERR_HTTP2_PUSH_DISABLED","HTTP/2 client has disabled push streams");
    if (meta.pushed) throw error("ERR_HTTP2_NESTED_PUSH","A push stream cannot initiate another push stream");
    stream.pushResponse(fields,(err,res)=>callback(err,res?.stream));
  };
  stream.pushResponse=(fields,cb)=>{
    if(!pushAllowed() || meta.pushed || (fields[":authority"] && fields[":authority"]!==headers[":authority"]) ||
        (fields[":scheme"] && fields[":scheme"]!==headers[":scheme"])) {
      process.nextTick(cb,error("ERR_HTTP2_PUSH_DISABLED","Invalid push target"));
      return;
    }
    const values:Fields=Object.create(null);
    for(const [key,value] of Object.entries(fields)) {
      if(key.startsWith(":")) values[key]=value;
      else values[field(key,value)]=String(value);
    }
    try {
      (this as Server & {_pushResponse:(out:ServerResponse,m:Message,h:Fields,done:PushCallback)=>void})
        ._pushResponse(output,meta,values,cb);
    } catch(err) { process.nextTick(cb,err); }
  };
  Object.defineProperties(stream,{
    headersSent:{get:()=>output.headersSent},
    headRequest:{get:()=>meta.method==="HEAD"},
    aborted:{get:()=>aborted},
  });
  stream.priority=priority;
  function checkOpen() {
    if(stream.destroyed || stream.closed || stream.closedByUser)
      throw error("ERR_HTTP2_INVALID_STREAM","The stream has been destroyed");
  }
  function checkResponse(informational=false) {
    checkOpen();
    if(!stream.headersSent) return;
    if(informational) throw error("ERR_HTTP2_HEADERS_AFTER_RESPOND","Cannot specify additional headers after response initiated");
    throw error("ERR_HTTP2_HEADERS_SENT","Response has already been initiated.");
  }
  stream.respond=(input={},options={})=>{
    checkResponse();
    headerObject("options",options);
    const endStream=!!options.endStream;
    const trailers=!!options.waitForTrailers;
    if(!Array.isArray(input)) headerObject("headers",input);
    const fields:SentFields=Array.isArray(input) ? snapshot(input) : Object.assign(Object.create(null),input);
    const supplied=pseudoValue(fields,":status");
    const status=(Number(supplied)|0) || 200;
    if(status<200 || status>599) throw error("ERR_HTTP2_STATUS_INVALID","Invalid status code: "+status,RangeError);
    if(!Array.isArray(input) || supplied===undefined) fields[":status"]=status;
    validateFields(fields,"response",this.strictSingleValueFields);
    if(!Object.keys(fields).some(name=>name.toLowerCase()==="date")) {
      const sendDate=options.sendDate;
      if(sendDate==null || sendDate) fields.date=new Date().toUTCString();
    }
    const wire=outgoing(fields);
    // Options, headers or value coercion may have committed a response.
    checkResponse();
    output.writeHead(status,wire);
    stream.sentHeaders=fields;
    waitForTrailers=trailers;
    output.flushHeaders();
    activity();
    if(endStream) stream.end();
    else if(meta.method==="HEAD" || [204,205,304].includes(status)) {
      process.nextTick(()=>{if(!stream.writableEnded) stream.end();});
    }
    if(serverStreamFinish.hasSubscribers) {
      // READY | HEADERS_SENT, followed by HEAD_REQUEST and HAS_TRAILERS.
      const flags=0x1 | 0x4 | (meta.method==="HEAD" ? 0x8 : 0) | (waitForTrailers ? 0x20 : 0);
      serverStreamFinish.publish({stream,headers:fields,flags});
    }
  };
  Object.assign(stream,fileMethods(stream,meta.method==="HEAD"));
  Object.defineProperty(stream,"sentTrailers",{get:()=>sentTrailers});
  function checkTrailers() {
    checkOpen();
    if(sentTrailers) throw error("ERR_HTTP2_TRAILERS_ALREADY_SENT","Trailing headers have already been sent");
    if(!finishTrailers) throw error("ERR_HTTP2_TRAILERS_NOT_READY",
      "Trailing headers cannot be sent until after the wantTrailers event is emitted");
  }
  stream.sendTrailers=(input={})=>{
    checkTrailers();
    headerObject("headers",input);
    const fields=snapshot(input);
    validateFields(fields,"trailers",this.strictSingleValueFields);
    // A header getter may have closed the stream or submitted its own block.
    checkTrailers();
    output.addTrailers(fields);
    const response=output as ServerResponse & {_trailers:[string,string][]|Pair[]};
    response._trailers=markPairs(fields,response._trailers.map(([key,value])=>[key,value]));
    sentTrailers=fields;
    activity();
    setImmediate(releaseTrailers);
  };
  stream.additionalHeaders=input=>{
    checkResponse(true);
    headerObject("headers",input);
    const fields=snapshot(input);
    const status=Number(fields[":status"])|0;
    if(status===101) throw error("ERR_HTTP2_STATUS_101","HTTP status code 101 (Switching Protocols) is forbidden in HTTP/2");
    if(status<100 || status>=200)
      throw error("ERR_HTTP2_INVALID_INFO_STATUS","Invalid informational status code: "+status,RangeError);
    fields[":status"]=status;
    validateFields(fields,"response",this.strictSingleValueFields);
    const wire=outgoing(fields);
    checkResponse(true);
    output.writeInformation(status,wire);
    activity();
    (stream.sentInfoHeaders??=[]).push(fields);
  };
  // A response can finish while the peer is still uploading. Keep the
  // idle timer for that readable half until the stream actually closes.
  stream.setTimeout=(ms,cb)=>setIdleTimeout(stream,ms,cb,stream.session);
  const publishClose=trackStream(stream,"server");
  stream.close=(code=0,cb)=>{
    validateStreamClose(code,cb);
    if(stream.closed || stream.closedByUser) return;
    if(cb) stream.once("close",cb);
    const ending=stream.writableEnded;
    stream.closedByUser=true;
    stream.rstCode=code;
    clearIdleTimeout(stream);
    abortOpenWrite();
    if(!stream.destroyed && code!==0) stream.destroy();
    else if(!stream.destroyed) {
      // close(0) on an open writer requests NO_ERROR, even after respond().
      // An end already in progress must keep its DATA and trailing HEADERS.
      closingUpload=ending ? "drain" : "reset";
      if(ending) {
        if(!input.readableEnded) input.resume();
        releaseTrailers();
      } else {
        if(!input.complete) input.pause();
        if(!stream.writableEnded) stream.end();
        // With queued writes, _final owns the reset after the last callback.
        if(!stream.writableLength && !output.writableLength) resetOutput();
      }
      // Keep buffered data for active readers across a clean reset.
      if(!stream.readableEnded) {
        stream.push(null);
        if(!stream.readableDidRead && stream.readableFlowing===null) stream.resume();
        else stream.read(0);
      }
    }
    publishClose();
  };
  if(serverStreamCreated.hasSubscribers) serverStreamCreated.publish({stream,headers});
  if(serverStreamStart.hasSubscribers) serverStreamStart.publish({stream,headers});
  if(meta.pushed) {
    const res=new Http2ServerResponse(stream);
    process.nextTick(meta.pushed,null,res);
    return;
  }
  // The host exposes complete header blocks and records END_STREAM on
  // the original HEADERS frame, including ordinary and extended CONNECT.
  const flags=constants.NGHTTP2_FLAG_END_HEADERS |
    (meta.endAfterHeaders ? constants.NGHTTP2_FLAG_END_STREAM : constants.NGHTTP2_FLAG_NONE);
  const handled=stream.session.emit("stream",stream,headers,flags,raw);
  if((this.emit("stream",stream,headers,flags,raw) || handled) && !this.listenerCount("request")) return;
  const req=new Http2ServerRequest(stream,headers,{},raw);
  const res=new Http2ServerResponse(stream);
  if(meta.method==="CONNECT") {
    if(!this.emit("connect",req,res)) { res.statusCode=405;res.end(); }
    return;
  }
  if(headers.expect) {
    if(String(headers.expect).toLowerCase()==="100-continue") {
      if(this.emit("checkContinue",req,res)) return;
      res.writeContinue();
    } else {
      if(!this.emit("checkExpectation",req,res)) { res.statusCode=417;res.end(); }
      return;
    }
  }
  if(!this.emit("request",req,res)){ res.statusCode=404; res.end(); }
}
