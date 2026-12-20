// Spec: docs/specs/node-compat.md
// Keep the HTTP/1 host adapter private. HTTP/2 users operate on one stream,
// even when several requests share the same underlying TCP connection.
import {Duplex, Readable, Stream} from "node:stream";
import type {Socket} from "node:net";
import {Socket as NetSocket} from "./net.cjs";
import {validateHeaderName, validateHeaderValue, type IncomingMessage, type ServerResponse, type Server} from "node:http";
import {received} from "./argument-errors.ts";

type Value = string | number | string[];
type Fields = Record<string, Value>;
type Done = (error?: Error | null) => void;
type Message = {method:string; url:string; encrypted:boolean; authority?:string};
type ResponseOptions = {sendDate?:boolean; endStream?:boolean};
type Http2Stream = Duplex & {
  respond(headers:Fields, options?:ResponseOptions):void;
  sendTrailers(headers:Fields):void;
  setTimeout(ms:number, callback?:()=>void):void;
  close(code?:number, callback?:()=>void):void;
  socket:Socket;
  headersSent:boolean;
  rstCode?:number;
};

function error(code:string, message:string, Kind:ErrorConstructor = Error) {
  return Object.assign(new Kind(message),{code});
}
function string(name:string, value:unknown): asserts value is string {
  if (typeof value !== "string") throw error("ERR_INVALID_ARG_TYPE",
    'The "' + name + '" argument must be of type string. Received ' + received(value),TypeError);
}
function field(name:string, value:Value) {
  string("name",name);
  name=name.trim();
  if(name.startsWith(":")) throw error("ERR_HTTP2_PSEUDOHEADER_NOT_ALLOWED","Cannot set HTTP/2 pseudo-headers",TypeError);
  validateHeaderName(name);
  if(value == null) throw error("ERR_HTTP2_INVALID_HEADER_VALUE",
    'Invalid value "' + String(value) + '" for header "' + name + '"',TypeError);
  for (const item of Array.isArray(value) ? value : [value]) validateHeaderValue(name,String(item));
  return name.trim().toLowerCase();
}

function socketFor(stream:Http2Stream, socket:Socket) {
  // The Node compatibility socket exposes transport metadata but cannot
  // read or write raw frames on a multiplexed connection.
  return new Proxy(socket,{
    getPrototypeOf:()=>NetSocket.prototype,
    get(target,key) {
      if (key === "readable" || key === "writable" || key === "destroyed") return stream[key];
      if (key === "destroy") return (err?:Error)=>{
        // A completed response can still have its final DATA frame queued.
        if(err || !stream.writableEnded) stream.destroy(err);
        return stream.socket;
      };
      if (key === "setTimeout") return stream.setTimeout.bind(stream);
      if (["read","write","end","pause","resume"].includes(String(key))) {
        throw error("ERR_HTTP2_NO_SOCKET_MANIPULATION","HTTP/2 sockets should not be directly manipulated (e.g. read and written)");
      }
      const value = Reflect.get(target,key);
      return typeof value === "function" ? value.bind(target) : value;
    },
  });
}

export class Http2ServerRequest extends Readable {
  #stream:Http2Stream;
  #headers:Fields;
  #rawHeaders:string[];
  #trailers:Fields = Object.create(null);
  #rawTrailers:string[] = [];
  #complete = false;
  #aborted = false;
  get httpVersion() { return "2.0"; }
  get httpVersionMajor() { return 2; }
  get httpVersionMinor() { return 0; }
  get headers() { return this.#headers; }
  get rawHeaders() { return this.#rawHeaders; }
  get trailers() { return this.#trailers; }
  get rawTrailers() { return this.#rawTrailers; }
  get stream() { return this.#stream; }
  get complete() { return this.#complete; }
  get aborted() { return this.#aborted; }
  constructor(stream:Http2Stream, headers:Fields, _options:unknown = {}, rawHeaders:string[] = []) {
    super();
    this.#stream=stream;
    this.#headers=headers;
    this.#rawHeaders=rawHeaders;
    stream.on("timeout",()=>this.emit("timeout"));
    stream.on("data",(chunk:Buffer)=>{ if(!this.push(chunk)) stream.pause(); });
    stream.on("trailers",(headers:Fields)=>{
      Object.assign(this.trailers,headers);
      for (const [key,value] of Object.entries(headers)) this.rawTrailers.push(key,String(value));
    });
    stream.once("end",()=>{
      this.#complete=true;
      this.push(null);
      if(!this.readableLength) this.read(0);
    });
    stream.once("aborted",()=>{
      this.#aborted=true;
      this.#complete=true;
      this.emit("aborted");
    });
    stream.once("close",()=>{if(!this.destroyed) this.destroy();});
  }
  override _read() { this.stream.resume(); }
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
  setTimeout(ms:number, cb?:()=>void) { if(cb) this.once("timeout",cb); this.stream.setTimeout(ms); return this; }
}

let warned=false;
function warnStatus() {
  if(warned) return;
  warned=true;
  process.emitWarning("Status message is not supported by HTTP/2 (RFC7540 8.1.2.4)","UnsupportedWarning");
}

export class Http2ServerResponse extends Stream {
  #status=200;
  #fields:Fields = Object.create(null);
  #trailers:Fields = Object.create(null);
  #finished=false;
  #sendDate=true;
  #ended=false;
  #stream:Http2Stream;
  get finished() { return this.#ended; }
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
    stream.on("timeout",()=>this.emit("timeout"));
    stream.on("drain",()=>this.emit("drain"));
    stream.once("finish",()=>{this.#ended=this.#finished=true; this.emit("finish");});
    stream.once("close",()=>this.emit("close"));
  }
  get writableEnded() { return this.finished; }
  get writableFinished() { return this.#finished; }
  get writable() { return this.stream.writable; }
  get destroyed() { return this.stream.destroyed; }
  get socket() { return this.#finished ? undefined : this.stream.socket; }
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
  getHeaders():Fields { return Object.assign(Object.create(null),this.#fields); }
  setHeader(name:string,value:Value) {
    this.#check();
    this.#fields[field(name,value)]=value;
    return this;
  }
  appendHeader(name:string,value:Value) {
    const current=this.getHeader(name);
    return this.setHeader(name,current===undefined ? value : [current,value].flat().map(String));
  }
  removeHeader(name:string) {
    this.#check();
    string("name",name);
    if(name.trim().toLowerCase()==="date") this.sendDate=false;
    delete this.#fields[name.trim().toLowerCase()];
  }
  setTrailer(name:string,value:Value) { this.#trailers[field(name,value)]=value; }
  addTrailers(fields:Fields) { for(const [k,v] of Object.entries(fields)) this.setTrailer(k,v); }
  writeHead(status:number, message?:string|Fields|Value[], headers?:Fields|Value[]) {
    if(this.#finished || this.destroyed) return this;
    this.#check();
    this.statusCode=status;
    if(typeof message==="string") warnStatus();
    else if(message) headers=message;
    if(Array.isArray(headers)) {
      if(Array.isArray(headers[0])) headers=headers.flat();
      if(headers.length%2) throw error("ERR_INVALID_ARG_VALUE","Invalid header array",TypeError);
      const seen=new Set<string>();
      for(let i=0;i<headers.length;i+=2) {
        const k=headers[i], v=headers[i+1]!;
        string("name",k);
        if(seen.has(k.toLowerCase())) this.appendHeader(k,v);
        else this.setHeader(k,v);
        seen.add(k.toLowerCase());
      }
    } else if(headers) for(const [key,value] of Object.entries(headers)) this.setHeader(key,value);
    this.#fields[":status"]=this.statusCode;
    this.stream.respond(this.#fields,{sendDate:this.sendDate});
    return this;
  }
  flushHeaders() { if(!this.headersSent) this.writeHead(this.statusCode); }
  write(chunk:Uint8Array|string, encoding?:BufferEncoding|Done, cb?:Done) {
    if(typeof encoding==="function") {cb=encoding;encoding=undefined;}
    if(this.stream.rstCode!==undefined) {
      if(cb) process.nextTick(cb,error("ERR_HTTP2_INVALID_STREAM","The stream has been destroyed"));
      return false;
    }
    if(this.destroyed) return false;
    if(this.finished) {
      if(cb) process.nextTick(cb,error("ERR_STREAM_WRITE_AFTER_END","write after end"));
      return false;
    }
    this.flushHeaders();
    return this.stream.write(chunk,encoding ?? "utf8",cb);
  }
  end(chunk?:Uint8Array|string|Done, encoding?:BufferEncoding|Done, cb?:Done) {
    if(typeof chunk==="function") {cb=chunk;chunk=undefined;}
    if(typeof encoding==="function") {cb=encoding;encoding=undefined;}
    if(this.finished) { if(cb) process.nextTick(cb); return this; }
    this.flushHeaders();
    if(Object.keys(this.#trailers).length) this.stream.sendTrailers(this.#trailers);
    this.#ended=true;
    if(chunk!==undefined) this.stream.end(chunk,encoding ?? "utf8",cb);
    else this.stream.end(cb);
    return this;
  }
  destroy(error?:Error) { this.stream.destroy(error);return this; }
  setTimeout(ms:number, cb?:()=>void) { if(cb) this.once("timeout",cb); this.stream.setTimeout(ms);return this; }
  cork() { this.stream.cork(); }
  uncork() { this.stream.uncork(); }
}

export function dispatch(this:Server, input:IncomingMessage, output:ServerResponse, meta:Message) {
  const pseudo:Fields = {":path":meta.url, ":method":meta.method, ":scheme":meta.encrypted?"https":"http"};
  if(!input.headers.host && meta.authority) pseudo[":authority"]=meta.authority;
  const headers:Fields = Object.assign(Object.create(null),pseudo,input.headers);
  const raw=Object.entries(pseudo).flatMap(([key,value])=>[key,String(value)]).concat(input.rawHeaders);
  let timer:ReturnType<typeof setTimeout>|undefined;
  const stream=new Duplex({
    read() { input.resume(); },
    write(chunk,encoding,done) { timer?.refresh(); output.write(chunk,encoding,done); },
    final(done) { output.end(done); },
    destroy(err,done) {
      if(!output.writableFinished && !stream.writableEnded) {
        stream.emit("aborted");
        output.destroy();
      }
      if(!input.complete) input.destroy();
      done(err);
    },
  }) as Http2Stream;
  input.on("data",(chunk:Buffer)=>{ timer?.refresh(); if(!stream.push(chunk)) input.pause(); });
  input.once("end",()=>{
    if(input.rawTrailers.length) stream.emit("trailers",input.trailers);
    stream.push(null);
  });
  input.once("aborted",()=>stream.destroy());
  output.once("error",(err)=>stream.destroy(err));
  output.once("close",()=>{
    if(!output.writableFinished && !stream.destroyed) stream.destroy();
  });
  stream.socket=socketFor(stream,input.socket);
  Object.defineProperty(stream,"headersSent",{get:()=>output.headersSent});
  stream.respond=(fields={},options={})=>{
    const {":status":status=200,...rest}=fields;
    if(options.sendDate!==false && rest.date===undefined) rest.date=new Date().toUTCString();
    output.writeHead(Number(status),rest);
    output.flushHeaders();
    if(options.endStream) stream.end();
    else if(meta.method==="HEAD" || [204,205,304].includes(Number(status))) {
      process.nextTick(()=>{if(!stream.writableEnded) stream.end();});
    }
  };
  stream.sendTrailers=fields=>output.addTrailers(fields);
  function resetTimer() {
    clearTimeout(timer);
    timer=undefined;
  }
  stream.once("finish",resetTimer);
  stream.once("close",resetTimer);
  stream.setTimeout=(ms,cb)=>{
    if(!Number.isSafeInteger(ms)||ms<0) throw error("ERR_OUT_OF_RANGE","Invalid socket timeout",RangeError);
    resetTimer();
    if(cb) stream.once("timeout",cb);
    if(ms && !stream.destroyed && !stream.writableFinished) {
      timer=setTimeout(()=>stream.emit("timeout"),ms);
    }
    return stream;
  };
  stream.close=(code=0,cb)=>{
    if(cb) stream.once("close",cb);
    stream.rstCode=code;
    stream.end();
  };
  if(this.emit("stream",stream,headers,0,raw) && !this.listenerCount("request")) return;
  const req=new Http2ServerRequest(stream,headers,{},raw);
  const res=new Http2ServerResponse(stream);
  res.req=req;
  if(headers.expect) {
    if(String(headers.expect).toLowerCase()==="100-continue") {
      if(this.emit("checkContinue",req,res)) return;
    } else {
      if(!this.emit("checkExpectation",req,res)) { res.statusCode=417;res.end(); }
      return;
    }
  }
  if(!this.emit("request",req,res)){ res.statusCode=404; res.end(); }
}
