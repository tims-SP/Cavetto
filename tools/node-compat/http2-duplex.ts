// Spec: docs/specs/node-compat.md
// One outstanding read and write per direction. A Duplex can be supplied by
// the application without any native TCP, DNS, or listener capability.
import {Buffer} from "node:buffer";
import type {Duplex} from "node:stream";
import {read, rpc, sockets, write} from "./bridge.cjs";
import {kTimeout} from "./timer-key.ts";

type Session = {
  setTimeout(ms:number,callback?:()=>void):unknown;
  [kTimeout]:ReturnType<typeof setTimeout>|undefined;
};
const bound = new WeakSet<Duplex>();
export type Transport = Duplex & {encrypted?:boolean; alpnProtocol?:string};
export function bindDuplex(socket:Transport, server:boolean, settings:string) {
  if (!socket || typeof socket.read !== "function" || typeof socket.write !== "function" ||
      typeof socket.on !== "function" || typeof socket.destroy !== "function") {
    throw Object.assign(new TypeError("Expected a Duplex stream"),{code:"ERR_INVALID_ARG_TYPE"});
  }
  if (bound.has(socket)) throw Object.assign(new Error("The socket is already bound to an Http2Session"),
    {code:"ERR_HTTP2_SOCKET_BOUND"});
  const id:number = rpc("h2_duplex",server,!!socket.encrypted,settings);
  bound.add(socket);
  let session:Session|undefined;
  let ended=false;
  let reading=false;
  function consume() {
    if (ended || reading) return;
    reading=true;
    const chunk:Buffer|null = socket.read(Math.min(socket.readableLength || 1,16384));
    if (!chunk) { reading=false; return; }
    if (!write(id,0,chunk)) closed();
  }
  function eof() { if(!ended) rpc("h2_control",id,"end"); }
  function closed(error?:Error) {
    if (!ended) sockets.get(id)?.hostClosed(error?.message || "");
  }
  function release(force:boolean) {
    if(ended) return;
    ended=true;
    sockets.delete(id);
    rpc("h2_control",id,"close");
    socket.off("readable",consume).off("end",eof).off("error",closed).off("close",closed);
    if(socket.destroyed) return;
    if(force) socket.destroy();
    else {
      // A peer may still be flushing its GOAWAY. Half-close the writable
      // side and allow those bytes to drain before the Duplex auto-closes.
      socket.end();
      socket.resume();
    }
  }
  function attach(owner:Session) {
    session=owner;
    sockets.set(id,Object.assign(owner,{
      hostConsumed(){ owner[kTimeout]?.refresh(); reading=false; consume(); },
      hostWire(size:number) {
        const bytes:Uint8Array|null=read(id,size);
        if(!bytes) return closed();
        try {
          socket.write(Buffer.from(bytes.buffer,bytes.byteOffset,bytes.length),error=>{
            if(error) closed(error);
            // Let readable callbacks run before the next transport flush.
            else if(!ended) {
              owner[kTimeout]?.refresh();
              setImmediate(()=>{ if(!ended) rpc("h2_control",id,"ack"); });
            }
          });
        } catch(error) { closed(error instanceof Error ? error : new Error(String(error))); }
      },
    }));
    socket.on("error",closed).once("close",closed).once("end",eof).on("readable",consume);
    process.nextTick(consume);
  }
  const view = new Proxy(socket,{
    get(target,key) {
      // A supplied Duplex may have no timer API. The public socket belongs
      // to its HTTP/2 session and must not reconfigure the caller's stream.
      if(key==="setTimeout" && session) return session.setTimeout.bind(session);
      if(["read","write","pause","resume","end","destroy","emit"].includes(String(key))) {
        throw Object.assign(new Error("HTTP/2 sockets should not be directly manipulated"),
          {code:"ERR_HTTP2_NO_SOCKET_MANIPULATION"});
      }
      const value=Reflect.get(target,key);
      return typeof value==="function" ? value.bind(target) : value;
    },
  });
  return {id,attach,release,view};
}
