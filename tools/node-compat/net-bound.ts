// Spec: docs/specs/node-compat.md. The descriptor is informational. Adoption
// transfers the opaque reservation, never a descriptor passed in by JS.
import {rpc} from "./bridge.cjs";
import {isIP} from "./net-address.ts";
import {received} from "./argument-errors.ts";

interface Options {
  path?:string;
  host?:string;
  port?:number|string;
  reusePort?:boolean;
  ipv6Only?:boolean;
}
interface Binding {
  id:number;
  fd:number;
  address:string | {address:string; port:number; family:string};
}
const bindings=new WeakMap<object,Binding>();
const pipes=new WeakSet<object>();
const cleanup=new FinalizationRegistry<number>(id=>rpc("release_bound",id));
function attach(owner:object, value:Binding) {
  bindings.set(owner,value);
  cleanup.register(owner,value.id,owner);
}
function live(owner:object) {
  const value=bindings.get(owner);
  if (!value) throw Object.assign(Error("The bound socket has already been adopted by a server or socket"),
    {code:"ERR_SOCKET_HANDLE_ADOPTED"});
  return value;
}
function invalid(key:string,expected:string,value:unknown):never {
  throw Object.assign(TypeError('The "'+key+'" '+(key.includes(".")?"property":"argument")+' must be of type '+expected+'. Received '+received(value)),{code:"ERR_INVALID_ARG_TYPE"});
}
export function invalidValue(message:string):never {
  throw Object.assign(TypeError(message),{code:"ERR_INVALID_ARG_VALUE"});
}
export class BoundSocket {
  constructor(options:Options={}) {
    if(!options || typeof options!=="object" || Array.isArray(options)) invalid("options","object",options);
    const {path,reusePort=false,ipv6Only=false}=options;
    const host=options.host??(ipv6Only?"::":"0.0.0.0");
    const port=options.port??0;
    if(path!==undefined) {
      if(typeof path!=="string") invalid("options.path","string",path);
      if([options.host,options.port,options.reusePort,options.ipv6Only].some(v=>v!==undefined))
        invalidValue("The argument 'options' path is mutually exclusive with host, port, ipv6Only, and reusePort");
      pipes.add(this);
    } else {
      if(typeof reusePort!=="boolean") invalid("options.reusePort","boolean",reusePort);
      if(typeof ipv6Only!=="boolean") invalid("options.ipv6Only","boolean",ipv6Only);
      if(typeof host!=="string") invalid("options.host","string",host);
      if(!isIP(host)) invalidValue("The property 'options.host' must be a numeric IP address");
      if((typeof port!=="string"&&typeof port!=="number")||String(port).trim()===""||!Number.isInteger(+port)||+port<0||+port>65535)
        throw Object.assign(RangeError("options.port should be >= 0 and < 65536. Received "+received(port)+"."),{code:"ERR_SOCKET_BAD_PORT"});
    }
    try {
      const value=path!==undefined?rpc("bind_unix",path):rpc("bind_tcp",host,+port,!!ipv6Only,!!reusePort);
      attach(this,value as Binding);
    } catch (error) {
      if(error instanceof Error) Object.assign(error,{syscall:"bind",address:path??host,port:path===undefined?+port:undefined});
      throw error;
    }
  }
  get isPipe() {return pipes.has(this);}
  address() {
    const {address}=live(this);
    return typeof address==="string"?address:{...address};
  }
  fd() {return live(this).fd;}
  close() {live(this);release(this);}
  [Symbol.dispose]() {release(this);}
}

export function transfer(handle:BoundSocket,owner:object) {
  const binding=live(handle);
  cleanup.unregister(handle);
  bindings.delete(handle);
  attach(owner,binding);
  return binding;
}
// Keep the reservation in the host realm during a worker transfer. The
// original wrapper is invalidated only after the native inbox accepts it.
export function handoff(handle:BoundSocket) {
  const owner=Object.create(BoundSocket.prototype) as BoundSocket;
  const binding=transfer(handle,owner);
  if(typeof binding.address==="string") pipes.add(owner);
  return owner;
}
export function reserved(owner:object) {return bindings.get(owner);}
export function consumed(owner:object) {
  cleanup.unregister(owner);
  bindings.delete(owner);
}
export function release(owner:object) {
  const binding=bindings.get(owner);
  if(binding) {
    consumed(owner);
    rpc("release_bound",binding.id);
  }
}

// Only use this when propagating an earlier setup failure. Explicit
// release must still report any error from the host.
export function rollback(owner:object) {
  try { release(owner); }
  catch { /* Keep the original failure. */ }
}
