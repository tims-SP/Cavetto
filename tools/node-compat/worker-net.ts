// Spec: docs/specs/node-compat.md
// Worker-owned streams have one bounded read and one write awaiting the
// parent. They never receive a host callback or the parent reservation key.
import {EventEmitter} from "node:events";
import {Buffer} from "node:buffer";
import {Duplex} from "node:stream";
import {command,route,forget,reference,BoundSocket,consume,copy} from "./child-net-channel.ts";
import {chunkLimit,type Address,type NetReply,type Ticket} from "./thread-net-protocol.ts";
export {BoundSocket};
export {isIP,isIPv4,isIPv6} from "./net-address.ts";
type Done=(error?:Error|null)=>void;
type Connection=Extract<NetReply,{event:"connection"}>;

function error(frame:Extract<NetReply,{event:"error"}>) {
  return Object.assign(new Error(frame.message),{code:frame.code});
}
const accepted=Symbol("accepted");
export class Socket extends Duplex {
  readonly #id:number;
  readonly #local:Address|null;
  readonly #remote:Address|null;
  #pending:Done|undefined;
  #closed=false;
  #reading=false;
  constructor(token:typeof accepted,connection:Connection,allowHalfOpen:boolean) {
    super({allowHalfOpen,emitClose:false});
    if(token!==accepted) throw Object.assign(Error("Expected an accepted worker connection"),{code:"EACCES"});
    this.#id=connection.socket;
    this.#local=connection.local;
    this.#remote=connection.remote;
    route(this.#id,frame=>this.#receive(frame));
  }
  #receive(frame:NetReply) {
    switch(frame.event) {
      case "data":
        this.#reading=false;
        this.push(Buffer.from(frame.bytes,"base64"));
        break;
      case "end":this.push(null);break;
      case "written":
      case "finished": {
        const done=this.#pending;
        this.#pending=undefined;
        done?.();
        break;
      }
      case "error":this.destroy(error(frame));break;
      case "close":
        this.#closed=true;
        this.destroy();
        break;
    }
  }
  override _read() {
    if(!this.#reading && !this.destroyed) {
      this.#reading=true;
      command({kind:"net",op:"read",id:this.#id});
    }
  }
  override _write(chunk:Buffer,_encoding:BufferEncoding,done:Done) {
    let offset=0;
    const advance:Done=err=>{
      if(err || offset===chunk.byteLength) {done(err);return;}
      const next=chunk.subarray(offset,offset+chunkLimit);
      offset+=next.byteLength;
      this.#pending=advance;
      command({kind:"net",op:"write",id:this.#id,bytes:Buffer.from(next).toString("base64")});
    };
    advance();
  }
  override _final(done:Done) {
    this.#pending=done;
    command({kind:"net",op:"end",id:this.#id});
  }
  override _destroy(err:Error|null,done:Done) {
    forget(this.#id);
    if(!this.#closed) command({kind:"net",op:"destroy",id:this.#id});
    const pending=this.#pending;
    this.#pending=undefined;
    pending?.(err??new Error("Socket closed"));
    done(err);
    process.nextTick(()=>this.emit("close",Boolean(err)));
  }
  address(){return this.#local?copy(this.#local):{};}
  get localPort(){return typeof this.#local==="object"?this.#local?.port:undefined;}
  get localAddress(){return typeof this.#local==="object"?this.#local?.address:this.#local;}
  get localFamily(){return typeof this.#local==="object"?this.#local?.family:undefined;}
  get remotePort(){return typeof this.#remote==="object"?this.#remote?.port:undefined;}
  get remoteAddress(){return typeof this.#remote==="object"?this.#remote?.address:this.#remote;}
  get remoteFamily(){return typeof this.#remote==="object"?this.#remote?.family:undefined;}
  ref(){reference(this.#id,true);return this;}
  unref(){reference(this.#id,false);return this;}
}
export {Socket as Stream};
type Options={allowHalfOpen?:boolean;pauseOnConnect?:boolean};
type Listener=(socket:Socket)=>void;
export class Server extends EventEmitter {
  #ticket:Ticket|undefined;
  #listening=false;
  #ref=true;
  readonly #options:Options;
  constructor(options:Options|Listener={},listener?:Listener) {
    super();
    if(typeof options==="function") {listener=options;options={};}
    this.#options=options;
    if(listener) this.on("connection",listener);
  }
  listen(handle:BoundSocket,listener?:()=>void) {
    if(this.#ticket) throw Object.assign(Error("Server already listening"),{code:"ERR_SERVER_ALREADY_LISTEN"});
    if(!(handle instanceof BoundSocket)) throw Object.assign(Error("Expected transferred BoundSocket"),{code:"EACCES"});
    const ticket=consume(handle);
    const allowHalfOpen=!!this.#options.allowHalfOpen;
    this.#ticket=ticket;
    if(listener) this.once("listening",listener);
    route(ticket.id,frame=>{
      switch(frame.event) {
        case "listening":this.#listening=true;this.emit("listening");break;
        case "connection": {
          const socket=new Socket(accepted,frame,allowHalfOpen);
          if(this.#options.pauseOnConnect) socket.pause();
          if(!this.emit("connection",socket)) socket.destroy();
          else if(!socket.destroyed&&!socket.isPaused()) socket.read(0);
          break;
        }
        case "error":this.emit("error",error(frame));break;
        case "close":
          forget(ticket.id);
          this.#listening=false;
          this.#ticket=undefined;
          this.emit("close");
          break;
      }
    });
    command({kind:"net",id:ticket.id,op:"listen"});
    if(!this.#ref) reference(ticket.id,false);
    return this;
  }
  get listening(){return this.#listening;}
  address(){return this.#ticket?copy(this.#ticket.address):null;}
  close(listener?:(err?:Error)=>void) {
    if(!this.#ticket) {
      process.nextTick(()=>listener?.(Object.assign(new Error("Server is not running."),{code:"ERR_SERVER_NOT_RUNNING"})));
      return this;
    }
    if(listener) this.once("close",listener);
    this.#listening=false;
    command({kind:"net",id:this.#ticket.id,op:"close"});
    return this;
  }
  ref(){this.#ref=true;if(this.#ticket) reference(this.#ticket.id,true);return this;}
  unref(){this.#ref=false;if(this.#ticket) reference(this.#ticket.id,false);return this;}
}
export function createServer(options?:Options|Listener,listener?:Listener){return new Server(options,listener);}
