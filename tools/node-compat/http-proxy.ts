// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {isIPv4} from "./net-address.ts";

export const route=Symbol("HTTP proxy transport");
export type Env=Record<string,string|undefined>;

export function validateEnv(env:unknown):asserts env is Env {
  if(!env || typeof env!=="object" || Array.isArray(env)) {
    throw Object.assign(new TypeError("proxyEnv must be an object"),{code:"ERR_INVALID_ARG_TYPE"});
  }
}
function ipv4(s:string) {
  return s.split(".").reduce((n,part)=>n*256+Number(part),0);
}
function matches(entry:string,host:string,port:number) {
  if(entry==="*"||entry===host||entry===host+":"+port) return true;
  if(entry.startsWith(".")) return host===entry.slice(1)||host.endsWith(entry);
  if(entry.startsWith("*.")) return host.endsWith(entry.slice(1));
  const [start,end]=entry.split("-");
  return isIPv4(host)&&isIPv4(start)&&isIPv4(end)&&ipv4(start)<=ipv4(host)&&ipv4(host)<=ipv4(end);
}

export function proxyConfig(env:Env|undefined,protocol:string,global=false) {
  if(env===undefined) return null;
  validateEnv(env);
  const raw=protocol==="https:"?env.https_proxy||env.HTTPS_PROXY:env.http_proxy||env.HTTP_PROXY;
  if(!raw) return null;
  if(typeof raw!=="string") throw new TypeError("Invalid proxy URL");
  let url:URL;
  try {
    if(/[\r\n]/.test(raw)) throw Error();
    if(!global && !/^https?:\/\//.test(raw)) return null;
    url=new URL(raw);
  } catch {
    throw Object.assign(Error("Invalid proxy URL"),{code:"ERR_PROXY_INVALID_CONFIG"});
  }
  const secure=url.protocol==="https:";
  if(!secure && url.protocol!=="http:") {
    throw Object.assign(Error("Invalid URL protocol"),{code:"UND_ERR_INVALID_ARG",name:"InvalidArgumentError"});
  }
  const host=url.hostname.replace(/^\[|\]$/g,"");
  const auth=url.username||url.password?
    Buffer.from(decodeURIComponent(url.username)+":"+decodeURIComponent(url.password)).toString("base64"):undefined;
  const list=(env.no_proxy||env.NO_PROXY||"").toLowerCase().split(",").map(s=>s.trim());
  return {
    host,port:Number(url.port||(secure?443:80)),auth,secureProxy:secure?host:null,
    bypass:(name:string,port:number)=>list.some(entry=>matches(entry,name.toLowerCase(),port)),
  };
}
