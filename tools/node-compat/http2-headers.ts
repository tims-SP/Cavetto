// Spec: docs/specs/node-compat.md
import {validateHeaderName} from "./vendor/gjsify-http/validators.ts";
import {sensitiveHeaders} from "./http2-settings.ts";

const sequence=new WeakMap<Fields,string[]>();
// Raw arrays accept case-insensitive pseudoheader names. Keep the lookup
// separate so sentHeaders still exposes the spelling supplied by the caller.
const rawPseudo=new WeakMap<Fields,Fields>();
export function pseudoValue(fields:Fields,key:string) {
  return rawPseudo.get(fields)?.[key] ?? fields[key];
}
type Marks = {[sensitiveHeaders]?:string[]};
export type Fields = Record<string, string|number|string[]> & Marks;
export type Input = Fields | ((string|number)[] & Marks);
export type Pair = [string,string,boolean];

// sentHeaders keeps caller spelling and groups repeated raw names. Only
// the wire representation is lowercased. Keep symbol keys out of JSON.
export function snapshot(input:Input):Fields {
  return collectFields(input);
}

function collectFields(input:Input,values?:Fields):Fields {
  const fields:Fields=Object.create(null);
  if(!Array.isArray(input)) return Object.assign(fields,input);
  const order:string[]=[];
  for(let i=0;i+1<input.length;i+=2) {
    const key=input[i], value=input[i+1]!;
    if(typeof key!=="string") throw Object.assign(TypeError("Expected a header name"),{code:"ERR_INVALID_ARG_TYPE"});
    const lower=key.toLowerCase();
    order.push(lower);
    if(values && lower.startsWith(":")) values[lower]=value;
    const before=fields[key];
    if(before===undefined) fields[key]=value;
    else if(Array.isArray(before)) before.push(String(value));
    else fields[key]=[String(before),String(value)];
  }
  sequence.set(fields,order);
  const sensitive=input[sensitiveHeaders];
  if(sensitive) fields[sensitiveHeaders]=sensitive;
  return fields;
}

export function wireOrder(fields:Fields) {
  const keys=Object.keys(fields);
  const pseudo=keys.filter(k=>k.startsWith(":"));
  const raw=sequence.get(fields);
  const ordinary=raw ? raw.filter(k=>k && !k.startsWith(":")) :
    keys.filter(k=>k && !k.startsWith(":")).flatMap(k=>{
      const value=fields[k];
      return Array.isArray(value) ? value.map(()=>k.toLowerCase()) : k.toLowerCase();
    });
  if(raw) {
    const supplied=raw.filter(k=>k.startsWith(":"));
    const defaults=[":method",":authority",":scheme",":path"].filter(k=>pseudo.includes(k) && !supplied.includes(k));
    return [...defaults,...supplied,...ordinary];
  }
  return [...pseudo,...ordinary];
}

function reorder<T extends [string,...unknown[]]>(pairs:T[],order?:string[]) {
  if(!order?.length) return pairs;
  const groups=new Map<string,T[]>();
  for(const pair of pairs) {
    const key=pair[0].toLowerCase();
    if(!groups.has(key)) groups.set(key,[]);
    groups.get(key)!.push(pair);
  }
  const out:T[]=[];
  for(const key of order) {
    const pair=groups.get(key)?.shift();
    if(pair) out.push(pair);
  }
  for(const group of groups.values()) out.push(...group);
  return out;
}

export function rawFields(raw:string[],order?:string[]) {
  const pairs:[string,string][]=[];
  for(let i=0;i<raw.length;i+=2) pairs.push([raw[i]!,raw[i+1]!]);
  return reorder(pairs,order).flat();
}

export function requestFields(input:Input,origin:URL) {
  const raw:Fields|undefined=Array.isArray(input) ? Object.create(null) : undefined;
  const fields=collectFields(input,raw);
  if(raw) rawPseudo.set(fields,raw);
  const values=raw ?? fields;
  if(values[":method"]===undefined) fields[":method"]="GET";
  if(values[":method"]!=="CONNECT" || values[":protocol"]!==undefined) {
    if(values[":authority"]===undefined && (raw ? (input as {host?:unknown}).host : fields.host)===undefined) {
      fields[":authority"]=authority(origin);
    }
    if(values[":scheme"]===undefined) fields[":scheme"]=origin.protocol.slice(0,-1);
    if(values[":path"]===undefined) fields[":path"]="/";
  } else {
    if(values[":authority"]===undefined) {
      throw Object.assign(TypeError("The :authority header is required for CONNECT requests"),{code:"ERR_HTTP2_CONNECT_AUTHORITY"});
    }
    if(values[":scheme"]!==undefined) {
      throw Object.assign(TypeError("The :scheme header is forbidden for CONNECT requests"),{code:"ERR_HTTP2_CONNECT_SCHEME"});
    }
    if(values[":path"]!==undefined) {
      throw Object.assign(TypeError("The :path header is forbidden for CONNECT requests"),{code:"ERR_HTTP2_CONNECT_PATH"});
    }
  }
  return fields;
}

export function authority(origin:URL) {
  return origin.hostname+":"+(origin.port || (origin.protocol==="https:" ? "443" : "80"));
}

export function markPairs(fields:Marks|undefined,pairs:[string,string][]):Pair[] {
  const names=new Set(fields?.[sensitiveHeaders]?.map(name=>name.toLowerCase()));
  return reorder(pairs,fields && sequence.get(fields as Fields)).map(([k,v])=>[k.toLowerCase(),v,names.has(k.toLowerCase())]);
}

export function receivedFields(fields:Fields, sensitive:string[]=[]) {
  return Object.assign(Object.create(null) as Fields,fields,{[sensitiveHeaders]:sensitive});
}

const single=new Set([
  ":authority",":method",":path",":scheme",":status",":protocol","access-control-allow-credentials",
  "access-control-max-age","access-control-request-method","age","authorization",
  "content-encoding","content-language","content-length","content-location",
  "content-md5","content-range","content-type","date","dnt","etag","expires",
  "from","host","if-match","if-modified-since","if-none-match","if-range",
  "if-unmodified-since","last-modified","location","max-forwards","proxy-authorization",
  "range","referer","retry-after","tk","upgrade-insecure-requests","user-agent",
  "x-content-type-options",
]);
const connectionFields=new Set(["connection","upgrade","proxy-connection","transfer-encoding","keep-alive","http2-settings"]);
const pseudo=new Set([":method",":scheme",":authority",":path",":protocol"]);

export function validateFields(fields:Fields, kind:"request"|"response"|"trailers", strict=true) {
  const seen=new Set<string>();
  for(const [key,value] of Object.entries(fields)) {
    const k=key.toLowerCase();
    if(!key) continue;
    if(!k.startsWith(":")) validateHeaderName(key);
    if(connectionFields.has(k) || (k==="te" && String(value)!=="trailers")) {
      throw Object.assign(TypeError('HTTP/1 Connection specific headers are forbidden: "'+k+'"'),
        {code:"ERR_HTTP2_INVALID_CONNECTION_HEADERS"});
    }
    if(k.startsWith(":") && !(kind==="request" ? pseudo.has(k) : kind==="response" && k===":status")) {
      throw Object.assign(TypeError('"'+key+'" is an invalid pseudoheader or is used incorrectly'),
        {code:"ERR_HTTP2_INVALID_PSEUDOHEADER"});
    }
    if(strict && single.has(k) && (seen.has(k) || (Array.isArray(value) && value.length>1))) {
      throw Object.assign(TypeError('Header field "'+k+'" must only have a single value'),
        {code:"ERR_HTTP2_HEADER_SINGLE_VALUE"});
    }
    seen.add(k);
  }
}

// Coalesce differently cased spellings before HTTP/1's setHeader can
// overwrite them. The public sentHeaders snapshot remains case-preserving.
export function outgoing(fields:Fields) {
  const out:Fields=Object.create(null);
  for(const [key,value] of Object.entries(fields)) {
    if(!key || key.startsWith(":")) continue;
    const k=key.toLowerCase(),prev=out[k];
    if(prev===undefined) out[k]=value;
    else out[k]=[prev,value].flat().map(String);
  }
  sequence.set(out,wireOrder(fields).filter(k=>!k.startsWith(":")));
  if(fields[sensitiveHeaders]) out[sensitiveHeaders]=fields[sensitiveHeaders];
  return out;
}
