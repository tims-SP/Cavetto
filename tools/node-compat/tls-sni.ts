// Spec: docs/specs/node-compat.md
import {rpc} from "./bridge.cjs";
import {received} from "./argument-errors.ts";
import {contextIdentity,serverIdentity} from "./tls-context.ts";

type Options=Record<string,unknown>;

// The host keeps at most 64 named SNI entries plus the default context.
const MAX_NAMED=64;

function invalid(name:string,type:string,value:unknown):never {
  const label=name.includes(".")?"property":"argument";
  throw Object.assign(new TypeError('The "'+name+'" '+label+' must be '+type+'. Received '+received(value)),
    {code:"ERR_INVALID_ARG_TYPE"});
}

// Node accepts a single leading wildcard label only: "*.example.com".
function validateServername(name:unknown):string {
  if(!name) throw Object.assign(new Error('"servername" is required parameter for Server.addContext'),{code:"ERR_TLS_REQUIRED_SERVER_NAME"});
  if(typeof name!=="string") throw new TypeError("servername.replace is not a function");
  const lower=name.toLowerCase();
  if(name.length===0 || name.length>253) {
    throw Object.assign(new RangeError('The value of "servername" is out of range. It must be >= 1 && <= 253. Received '+name.length),
      {code:"ERR_OUT_OF_RANGE"});
  }
  if(name.includes("\0")) {
    throw Object.assign(new TypeError('The "servername" argument must not contain null bytes'),
      {code:"ERR_INVALID_ARG_VALUE"});
  }
  if(name.startsWith("*.")) {
    const rest=name.slice(2);
    if(rest.length===0 || rest.includes("*") || rest.startsWith(".") || rest.endsWith(".")) {
      throw Object.assign(new TypeError('The "servername" argument must be a valid hostname'),
        {code:"ERR_INVALID_ARG_VALUE"});
    }
    return lower;
  }
  if(name.includes("*")) {
    throw Object.assign(new TypeError('The "servername" argument must be a valid hostname'),
      {code:"ERR_INVALID_ARG_VALUE"});
  }
  return lower;
}

function validateContext(context:unknown):object {
  if(context===null || typeof context!=="object") {
    invalid("context","an instance of SecureContext",context);
  }
  return context;
}

// Per-server SNI registry. Entries are keyed by the exact servername pattern
// and hold the identity digest installed for that name.
const registries=new WeakMap<object,Map<string,string>>();
const defaults=new WeakMap<object,string>();

function registry(server:object):Map<string,string> {
  let map=registries.get(server);
  if(!map) {
    map=new Map();
    registries.set(server,map);
  }
  return map;
}

function digestOf(context:object):string {
  const digest=contextIdentity(context) ?? serverIdentity(context as Options);
  if(digest===undefined || !rpc("tls_context_check",digest)) {
    throw Object.assign(new Error("TLS identity must be installed by the host"),{code:"EACCES"});
  }
  return digest;
}

export function keyCertIdentity(context:unknown):string {
  if(context===null || typeof context!=="object" || Array.isArray(context)) {
    invalid("context","of type object",context);
  }
  const opts=context as Options;
  const hasIdentity=contextIdentity(context)!==undefined || opts.key!=null || opts.cert!=null || opts.pfx!=null;
  if(!hasIdentity) throw new Error("SetKeyCert");
  return digestOf(context as object);
}

// Push the current registry to the native listener. The host rejects any
// identity that was not installed, so a stale digest surfaces as EACCES.
function sync(server:object,id:unknown):void {
  if(typeof id!=="number" || (server as {_listening?:boolean})._listening!==true) return;
  const map=registries.get(server);
  if(map) {
    for(const [pattern,digest] of map) {
      rpc("tls_context_set",id,pattern,digest);
    }
  }
  const fallback=defaults.get(server);
  if(fallback!==undefined) rpc("tls_context_set",id,null,fallback);
}

export function addContext(server:object,servername:unknown,context:unknown):undefined {
  const pattern=validateServername(servername);
  const ctx=validateContext(context);
  const digest=digestOf(ctx);
  const map=registry(server);
  if(!map.has(pattern) && map.size>=MAX_NAMED) {
    throw Object.assign(new Error("Too many SNI contexts registered"),{code:"ERR_TLS_SNI_CONTEXT_LIMIT"});
  }
  const id=(server as {_id?:unknown})._id;
  if(typeof id==="number" && (server as {_listening?:boolean})._listening===true) rpc("tls_context_set",id,pattern,digest);
  map.delete(pattern);
  map.set(pattern,digest);
  return undefined;
}

export function setSecureContext(server:object,options:unknown):undefined {
  if(options===null || typeof options!=="object" || Array.isArray(options)) {
    invalid("options","of type object",options);
  }
  const digest=digestOf(options);
  const id=(server as {_id?:unknown})._id;
  if(typeof id==="number" && (server as {_listening?:boolean})._listening===true) rpc("tls_context_set",id,null,digest);
  defaults.set(server,digest);
  return undefined;
}

// Called after the listener exists so registrations made before listen() are
// installed before the first handshake can be accepted.
export function syncContexts(server:object):void {
  sync(server,(server as {_id?:unknown})._id);
}
