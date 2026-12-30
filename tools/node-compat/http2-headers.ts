// Spec: docs/specs/node-compat.md
import {validateHeaderName} from "./vendor/gjsify-http/validators.ts";
import {sensitiveHeaders} from "./http2-settings.ts";

const sequence=new WeakMap<SentFields,string[]>();
// Raw arrays accept case-insensitive pseudoheader names. Keep the lookup
// separate so sentHeaders still exposes the spelling supplied by the caller.
const rawPseudo=new WeakMap<SentFields,Fields>();
export function pseudoValue(fields:SentFields,key:string) {
  return rawPseudo.get(fields)?.[key] ?? fields[key];
}
type Marks = {[sensitiveHeaders]?:string[]};
export type Fields<T=string> = Record<string, string|number|T[]> & Marks;
export type SentFields = Fields<string|number>;
export type Input = Fields | ((string|number)[] & Marks);
export type Pair = [string,string,boolean];

// sentHeaders keeps caller spelling and groups repeated raw names. Only
// the wire representation is lowercased. Keep symbol keys out of JSON.
export function snapshot(input:Fields):Fields;
export function snapshot(input:Input):SentFields;
export function snapshot(input:Input):SentFields {
  const fields:SentFields=Object.create(null);
  if(!Array.isArray(input)) return Object.assign(fields,input);
  const values:Fields=Object.create(null);
  const order:string[]=[];
  for(let i=0;i+1<input.length;i+=2) {
    const key=input[i], value=input[i+1]!;
    if(typeof key!=="string") throw Object.assign(TypeError("Expected a header name"),{code:"ERR_INVALID_ARG_TYPE"});
    const lower=key.toLowerCase();
    order.push(key);
    if(lower.startsWith(":")) values[lower]=value;
    const before=fields[key];
    if(before===undefined) fields[key]=value;
    else if(Array.isArray(before)) before.push(value);
    else fields[key]=[before,value];
  }
  rawPseudo.set(fields,values);
  sequence.set(fields,order);
  const sensitive=input[sensitiveHeaders];
  if(sensitive) fields[sensitiveHeaders]=sensitive;
  return fields;
}

export function wireOrder(fields:SentFields) {
  const keys=Object.keys(fields);
  const pseudo=keys.filter(k=>k.startsWith(":"));
  const raw=sequence.get(fields)?.map(key=>key.toLowerCase());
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

function reorder<T extends [string,...unknown[]]>(pairs:T[],order?:string[],exact=false) {
  if(!order?.length) return pairs;
  const groups=new Map<string,T[]>();
  for(const pair of pairs) {
    const key=exact ? pair[0] : pair[0].toLowerCase();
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
  const fields=snapshot(input);
  const raw=rawPseudo.get(fields);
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

// A caller may wait for "continue" before writing the body. Inspect the
// supplied spellings and array values without rewriting sentHeaders.
export function expectsContinue(fields:SentFields) {
  for(const [name,value] of Object.entries(fields)) {
    if(name.toLowerCase()!=="expect") continue;
    for(const item of Array.isArray(value) ? value : [value]) {
      if(typeof item==="string" && item.toLowerCase()==="100-continue") return true;
    }
  }
  return false;
}

export function authority(origin:URL) {
  return origin.hostname+":"+(origin.port || (origin.protocol==="https:" ? "443" : "80"));
}

// Keep spellings distinct until occurrences are back in their original order.
// For example X:1, x:2, X:3 is grouped as X:[1,3], x:2 by sentHeaders.
export function ordinaryPairs(fields:SentFields) {
  const pairs:[string,string][]=[];
  for(const [key,value] of Object.entries(fields)) {
    if(!key || key.startsWith(":") || value===undefined) continue;
    for(const item of Array.isArray(value) ? value : [value]) pairs.push([key,String(item)]);
  }
  return pairs;
}

export function markPairs(fields:Marks|undefined,pairs:[string,string][]):Pair[] {
  const names=new Set(fields?.[sensitiveHeaders]?.map(name=>name.toLowerCase()));
  return reorder(pairs,fields && sequence.get(fields as SentFields),true).map(([k,v])=>[k.toLowerCase(),v,names.has(k.toLowerCase())]);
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

export function validateFields(fields:SentFields, kind:"request"|"response"|"trailers", strict=true) {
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
export function outgoing(fields:SentFields) {
  const out:Fields=Object.create(null);
  for(const [key,value] of reorder(ordinaryPairs(fields),sequence.get(fields),true)) {
    const k=key.toLowerCase(),prev=out[k];
    if(prev===undefined) out[k]=value;
    else if(Array.isArray(prev)) prev.push(value);
    else out[k]=[String(prev),value];
  }
  sequence.set(out,wireOrder(fields).filter(k=>!k.startsWith(":")));
  if(fields[sensitiveHeaders]) out[sensitiveHeaders]=fields[sensitiveHeaders];
  return out;
}
