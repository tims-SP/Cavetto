// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {DomError} from "./dom-exception.ts";
import {Event,EventTarget,MessageEvent,CloseEvent} from "./message-events.ts";
import {rpc,sockets,write,nextId} from "./bridge.cjs";
import {isIP} from "./net.cjs";
import {promises as dns} from "./dns.cjs";

const LIMIT=8*1024*1024;
const CHUNK=65535;
const states={CONNECTING:0,OPEN:1,CLOSING:2,CLOSED:3};
type Packet={kind:number;bytes:Buffer|Blob;offset:number};
type Handshake={protocol:string};
type Handler=(event:MessageEvent)=>void;
type Options={protocols?:string|string[]};

function parse(input:string|URL,options:string|string[]|Options|null) {
  let url:URL;
  try { url=new URL(String(input)); }
  catch { throw new DomError("Invalid URL","SyntaxError"); }
  if(url.protocol==="http:") url.protocol="ws:";
  if(url.protocol==="https:") url.protocol="wss:";
  if(!["ws:","wss:"].includes(url.protocol)||url.href.includes("#")) {
    throw new DomError("Invalid WebSocket URL","SyntaxError");
  }
  const value=options && typeof options==="object" && !Array.isArray(options)?options.protocols:options;
  const list=Array.isArray(value)?value.map(String):value==null?[]:[String(value)];
  if(new Set(list.map(p=>p.toLowerCase())).size!==list.length || list.some(p=>!/^[!#$%&'*+.^_\x60|~0-9A-Za-z-]+$/.test(p))) {
    throw new DomError("Invalid Sec-WebSocket-Protocol value","SyntaxError");
  }
  return {url,protocols:list.join(", ")};
}

export class WebSocket extends EventTarget {
  #url:URL;
  #id:number|null=null;
  #state=states.CONNECTING;
  #type="blob";
  #protocol="";
  #queued=0;
  #queue:Packet[]=[];
  #chunks:Buffer[]=[];
  #handlers=new Map<string,Handler>();
  constructor(input:string|URL,options:string|string[]|Options|null=[]) {
    super();
    if(!arguments.length) throw new TypeError("WebSocket constructor: 1 argument required, but 0 found.");
    const {url,protocols}=parse(input,options);
    this.#url=url;
    queueMicrotask(()=>this.#connect(protocols).catch(e=>this.#fail(e)));
  }
  get url(){return this.#url.href;}
  get protocol(){return this.#protocol;}
  get extensions(){return "";}
  get bufferedAmount(){return this.#queued;}
  get readyState(){return this.#state;}
  get binaryType(){return this.#type;}
  set binaryType(value:string){this.#type=value==="arraybuffer"?value:"blob";}
  get [Symbol.toStringTag](){return "WebSocket";}
  #listen(name:string,fn:Handler|null) {
    const old=this.#handlers.get(name);
    if(old) this.removeEventListener(name,old);
    this.#handlers.delete(name);
    if(typeof fn==="function") {
      this.#handlers.set(name,fn);
      this.addEventListener(name,fn);
    }
  }
  get onopen(){return this.#handlers.get("open")??null;}
  set onopen(fn:Handler|null){this.#listen("open",fn);}
  get onerror(){return this.#handlers.get("error")??null;}
  set onerror(fn:Handler|null){this.#listen("error",fn);}
  get onclose(){return this.#handlers.get("close")??null;}
  set onclose(fn:Handler|null){this.#listen("close",fn);}
  get onmessage(){return this.#handlers.get("message")??null;}
  set onmessage(fn:Handler|null){this.#listen("message",fn);}

  async #connect(protocols:string) {
    if(this.#state!==states.CONNECTING) return;
    const url=this.#url,secure=url.protocol==="wss:";
    const host=url.hostname.replace(/^\[|\]$/g,"");
    const ip=isIP(host)?host:(await dns.lookup(host)).address;
    if(this.#state!==states.CONNECTING) return;
    const id:number=rpc("connect",ip,Number(url.port||(secure?443:80)),secure?host:null,secure,false,null,null,false,{url:url.href,protocols});
    this.#id=id;
    sockets.set(id,{
      hostConnected:(info:Handshake)=>{
        this.#protocol=info.protocol;
        this.#state=states.OPEN;
        rpc("command",id,"resume");
        this.dispatchEvent(new Event("open"));
      },
      hostCloseFrame:(code:number,reason:string)=>this.#finish(code,reason),
      hostWritten:()=>this.#advance(),
      hostData:(chunk:Uint8Array)=>this.#receive(chunk),
      hostClosed:(reason:string)=>this.#fail(new Error(reason||"Socket closed")),
    });
  }
  #receive(chunk:Uint8Array) {
    const tag=chunk[0]!;
    this.#chunks.push(Buffer.from(chunk.subarray(1)));
    rpc("command",this.#id,"resume");
    if(!(tag&128)) return;
    const bytes=Buffer.concat(this.#chunks);
    this.#chunks=[];
    const data=(tag&127)===1?bytes.toString():this.#type==="blob"?new Blob([Uint8Array.from(bytes)]):Uint8Array.from(bytes).buffer;
    this.dispatchEvent(new MessageEvent("message",{data,origin:this.#url.origin}));
  }
  #finish(code:number,reason:string,error?:unknown) {
    if(this.#state===states.CLOSED) return;
    this.#state=states.CLOSED;
    this.#queue=[];
    this.#chunks=[];
    if(this.#id!==null) {
      sockets.delete(this.#id);
      rpc("command",this.#id,"close");
      this.#id=null;
    }
    if(error) this.dispatchEvent(Object.assign(new Event("error"),{error,message:String(error)}));
    this.dispatchEvent(new CloseEvent("close",{code,reason,wasClean:code!==1006}));
  }
  #fail(error:unknown){this.#finish(1006,"",error);}
  #enqueue(kind:number,bytes:Buffer|Blob) {
    const size=bytes instanceof Blob?bytes.size:bytes.length;
    if(this.#queued+size>LIMIT || this.#queue.length>=4096) {
      this.#state=states.CLOSING;
      queueMicrotask(()=>this.#fail(new Error("WebSocket queue full")));
      return;
    }
    if(kind!==8) this.#queued+=size;
    this.#queue.push({kind,bytes,offset:0});
    if(this.#queue.length===1) this.#pump();
  }
  #advance() {
    const packet=this.#queue[0];
    if(!packet || packet.bytes instanceof Blob) return;
    if(packet.offset===packet.bytes.length) {
      if(packet.kind!==8) this.#queued-=packet.bytes.length;
      this.#queue.shift();
    }
    this.#pump();
  }
  #pump() {
    const packet=this.#queue[0];
    if(!packet) return;
    const {kind,bytes,offset}=packet;
    if(bytes instanceof Blob) {
      bytes.arrayBuffer().then(data=>{
        packet.bytes=Buffer.from(data);
        this.#pump();
      },e=>this.#fail(e));
      return;
    }
    const end=Math.min(bytes.length,offset+CHUNK);
    const block=Buffer.alloc(end-offset+1);
    block[0]=kind|(end===bytes.length?128:0);
    block.set(bytes.subarray(offset,end),1);
    packet.offset=end;
    if(!write(this.#id,nextId(),block)) queueMicrotask(()=>this.#fail(new Error("WebSocket write failed")));
  }
  send(value:unknown) {
    if(!arguments.length) throw new TypeError("WebSocket.send requires a value");
    if(this.#state===states.CONNECTING) throw new DomError("Socket not open","InvalidStateError");
    if(this.#state!==states.OPEN) return;
    if(value instanceof Blob) this.#enqueue(2,value);
    else if(ArrayBuffer.isView(value)) this.#enqueue(2,Buffer.from(new Uint8Array(value.buffer,value.byteOffset,value.byteLength)));
    else if(value instanceof ArrayBuffer) this.#enqueue(2,Buffer.from(new Uint8Array(value)));
    else this.#enqueue(1,Buffer.from(String(value)));
  }
  close(code?:number,reason="") {
    if(code!==undefined) {
      code=Number(code)&65535;
      if(code!==1000&&(code<3000||code>4999)) throw new DomError("Invalid close code","InvalidAccessError");
    }
    const text=Buffer.from(String(reason));
    if(text.length>123) throw new DomError("Close reason exceeds 123 bytes","SyntaxError");
    if(this.#state>=states.CLOSING) return;
    const early=this.#state===states.CONNECTING;
    this.#state=states.CLOSING;
    if(early) {
      if(this.#id!==null) sockets.delete(this.#id);
      queueMicrotask(()=>this.#fail(new Error("Connection closed before opening")));
      return;
    }
    const bytes=Buffer.alloc(code===undefined&&!text.length?0:2+text.length);
    if(bytes.length) {bytes.writeUInt16BE(code??1000);bytes.set(text,2);}
    this.#enqueue(8,bytes);
  }
}
Object.defineProperty(WebSocket,"name",{value:"WebSocket",configurable:true});
for(const [name,value] of Object.entries(states)) {
  for(const obj of [WebSocket,WebSocket.prototype]) Object.defineProperty(obj,name,{value,enumerable:true});
}
for(const key of Object.keys(Object.getOwnPropertyDescriptors(WebSocket.prototype))) {
  if(key!=="constructor") Object.defineProperty(WebSocket.prototype,key,{enumerable:true});
}
