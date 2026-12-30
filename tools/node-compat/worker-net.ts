// Spec: docs/specs/node-compat.md
// Worker-owned streams have one bounded read and one write awaiting the
// parent. They never receive a host callback or the parent reservation key.
import {EventEmitter} from "node:events";
import {Buffer} from "node:buffer";
import {Duplex} from "node:stream";
import {command,stopNet,route,forget,reference,BoundSocket,listenBound,copy} from "./child-net-channel.ts";
import {chunkLimit,type Address,type NetReply,type Ticket} from "./thread-net-protocol.ts";
export {BoundSocket};
export {isIP,isIPv4,isIPv6,BlockList,SocketAddress} from "./net-address.ts";
type Done=(error?:Error|null)=>void;
type Connection=Extract<NetReply,{event:"connection"}>;

function error(frame:Extract<NetReply,{event:"error"}>) {
  return Object.assign(new Error(frame.message),{code:frame.code});
}
function asError(reason:unknown) { return reason instanceof Error ? reason : new Error(String(reason)); }
const accepted=Symbol("accepted");
export class Socket extends Duplex {
  readonly #id:number;
  #local:Address|null;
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
      try { command({kind:"net",op:"read",id:this.#id}); }
      catch (failure) {
        this.#reading=false;
        this.destroy(asError(failure));
      }
    }
  }
  override _write(chunk:Buffer,_encoding:BufferEncoding,done:Done) {
    let offset=0;
    const advance:Done=err=>{
      if(err || offset===chunk.byteLength) {done(err);return;}
      // Each continuation runs in a new service turn. A later slice can
      // encounter backpressure even after the previous slice was written.
      try {
        const next=chunk.subarray(offset,offset+chunkLimit);
        offset+=next.byteLength;
        const bytes=Buffer.from(next).toString("base64");
        this.#pending=advance;
        command({kind:"net",op:"write",id:this.#id,bytes});
      } catch (failure) {
        this.#pending=undefined;
        done(asError(failure));
      }
    };
    advance();
  }
  override _final(done:Done) {
    this.#pending=done;
    try { command({kind:"net",op:"end",id:this.#id}); }
    catch (failure) {
      this.#pending=undefined;
      done(asError(failure));
    }
  }
  override _destroy(err:Error|null,done:Done) {
    this.#local=null;
    forget(this.#id);
    if(!this.#closed) {
      try { stopNet(this.#id,"destroy"); }
      catch (failure) { err ??= asError(failure); }
    }
    const pending=this.#pending;
    this.#pending=undefined;
    try { pending?.(err??new Error("Socket closed")); }
    finally {
      try { done(err); }
      finally { process.nextTick(()=>this.emit("close",Boolean(err))); }
    }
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
  #pipeName:string|undefined;
  #listening=false;
  #starting=false;
  #closing=false;
  #ref=true;
  readonly #options:Options;
  constructor(options:Options|Listener={},listener?:Listener) {
    super();
    if(typeof options==="function") {listener=options;options={};}
    // Snapshot user getters before adopting any reservation or connection.
    this.#options={...options};
    if(typeof listener==="function") this.on("connection",listener);
  }
  listen(input:BoundSocket|{handle:BoundSocket},listener?:()=>void) {
    if(this.#ticket || this.#starting) throw Object.assign(Error("Server already listening"),{code:"ERR_SERVER_ALREADY_LISTEN"});
    const allowHalfOpen=!!this.#options.allowHalfOpen;
    const pauseOnConnect=!!this.#options.pauseOnConnect;
    this.#starting=true;
    let ticket: Ticket;
    let referenced: boolean;
    try {
      const handle=input instanceof BoundSocket?input:input?.handle;
      if(!(handle instanceof BoundSocket)) throw Object.assign(Error("Expected transferred BoundSocket"),{code:"EACCES"});
      if(listener) this.once("listening",listener);
      referenced=this.#ref;
      try { ticket=listenBound(handle,referenced); }
      catch (error) {
        try { if(listener) this.off("listening",listener); }
        catch { /* Preserve the original listenBound failure. */ }
        throw error;
      }
    } finally { this.#starting=false; }
    this.#ticket=ticket;
    route(ticket.id,frame=>{
      if(this.#ticket!==ticket) return;
      switch(frame.event) {
        case "listening":
          // Commit only a host-confirmed address, even if close() raced
          // with the acknowledgement and suppresses the public event.
          this.#pipeName=typeof ticket.address==="string"?ticket.address:undefined;
          if(!this.#closing) {
            this.#listening=true;
            listener=undefined;
            this.emit("listening");
          }
          break;
        case "connection": {
          const socket=new Socket(accepted,frame,allowHalfOpen);
          if(pauseOnConnect) socket.pause();
          if(!this.emit("connection",socket)) socket.destroy();
          else if(!socket.destroyed&&!socket.isPaused()) socket.read(0);
          break;
        }
        case "error":this.emit("error",error(frame));break;
        case "close":
          forget(ticket.id);
          this.#listening=false;
          this.#closing=false;
          this.#ticket=undefined;
          if(listener) this.off("listening",listener);
          this.emit("close");
          break;
      }
    },referenced);
    return this;
  }
  get listening(){return this.#listening;}
  address() {
    const address=this.#ticket?.address??this.#pipeName;
    if(address===undefined || (this.#closing && typeof address!=="string")) return null;
    return copy(address);
  }
  close(listener?:(err?:Error)=>void) {
    if(!this.#ticket) {
      process.nextTick(()=>listener?.(Object.assign(new Error("Server is not running."),{code:"ERR_SERVER_NOT_RUNNING"})));
      return this;
    }
    if(this.#closing) {
      if(listener) this.once("close",()=>listener(Object.assign(new Error("Server is not running."),{code:"ERR_SERVER_NOT_RUNNING"})));
      return this;
    }
    if(listener) this.once("close",listener);
    if(this.#closing) return this;
    this.#closing=true;
    try { stopNet(this.#ticket.id,"close"); }
    catch (failure) {
      this.#closing=false;
      try { if(listener) this.off("close",listener); }
      catch { /* Preserve the original stopNet failure. */ }
      throw failure;
    }
    this.#listening=false;
    return this;
  }
  ref(){if(this.#ticket) reference(this.#ticket.id,true);this.#ref=true;return this;}
  unref(){if(this.#ticket) reference(this.#ticket.id,false);this.#ref=false;return this;}
}
export function createServer(options?:Options|Listener,listener?:Listener){return new Server(options,listener);}
