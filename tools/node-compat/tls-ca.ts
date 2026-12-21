// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {rpc} from "./bridge.cjs";
import {received} from "./argument-errors.ts";

const cache = new Map<string,readonly string[]>();
let replaced = false;
export function hasDefaultOverride() { return replaced; }

export function getCACertificates(type:unknown="default"):readonly string[] {
  if (typeof type !== "string") {
    throw Object.assign(new TypeError('The "type" argument must be of type string. Received '+received(type)),{code:"ERR_INVALID_ARG_TYPE"});
  }
  const existing = cache.get(type);
  if (existing) return existing;
  let roots:string[];
  switch (type) {
    case "default":
      roots = [...new Set([...getCACertificates("bundled"),...getCACertificates("extra")])];
      break;
    case "bundled": case "system": case "extra":
      roots = rpc("tls_get_ca",type);
      break;
    default:
      throw Object.assign(new TypeError('The argument \'type\' is invalid. Received '+received(type)),{code:"ERR_INVALID_ARG_VALUE"});
  }
  cache.set(type,Object.freeze(roots));
  return roots;
}

export function setDefaultCACertificates(certs:unknown):void {
  if (!Array.isArray(certs)) {
    throw Object.assign(new TypeError('The "certs" argument must be an instance of Array. Received '+received(certs)),{code:"ERR_INVALID_ARG_TYPE"});
  }
  const input:string[]=[];
  for (let i=0,n=certs.length;i<n;i++) {
    const value:unknown=certs[i];
    if (typeof value==="string") input.push(value);
    else if (ArrayBuffer.isView(value)) input.push(Buffer.from(value.buffer,value.byteOffset,value.byteLength).toString("utf8"));
    else throw Object.assign(new TypeError('The "certs['+i+']" argument must be of type string or an instance of ArrayBufferView. Received '+received(value)),{code:"ERR_INVALID_ARG_TYPE"});
  }
  const roots:string[]=rpc("tls_set_ca",input);
  cache.set("default",Object.freeze(roots));
  replaced=true;
}
