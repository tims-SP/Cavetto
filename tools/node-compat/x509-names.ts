// Spec: docs/specs/node-compat.md
// Read-only identity queries on a parsed certificate. Never used to authorize TLS.
import {AsnParser} from "@peculiar/asn1-schema";
import {SubjectAlternativeName} from "@peculiar/asn1-x509";
import type {Name} from "@peculiar/asn1-x509";
import {isIP,SocketAddress} from "./net-address.ts";
import {received} from "./argument-errors.ts";

type Kind="name"|"email"|"ip";
function invalid(message="Invalid name"):never {
  throw Object.assign(new TypeError(message),{code:"ERR_INVALID_ARG_VALUE"});
}
function expect(name:string,value:unknown,type:string) {
  if(typeof value!==type || value===null || (type==="object" && Array.isArray(value))) {
    const label=name.includes(".")?"property":"argument";
    throw Object.assign(new TypeError('The "'+name+'" '+label+' must be of type '+type+'. Received '+received(value)),{code:"ERR_INVALID_ARG_TYPE"});
  }
}
function flags(options:unknown={}) {
  expect("options",options,"object");
  const {subject="default",wildcards=true,partialWildcards=true,multiLabelWildcards=false,
    singleLabelSubdomains=false}={...options as Record<string,unknown>};
  expect("options.subject",subject,"string");
  for(const [key,value] of Object.entries({wildcards,partialWildcards,multiLabelWildcards,singleLabelSubdomains})) {
    expect("options."+key,value,"boolean");
  }
  if(subject!=="always" && subject!=="never" && subject!=="default") {
    invalid("The property 'options.subject' is invalid. Received '"+String(subject)+"'");
  }
  return {subject,wildcards,partialWildcards,multiLabelWildcards,singleLabelSubdomains};
}
const fold=(s:string)=>s.replace(/[A-Z]/g,c=>c.toLowerCase());
function hostMatches(pattern:string,input:string,f:ReturnType<typeof flags>) {
  const host=fold(input), dns=fold(pattern);
  if(dns===host) return true;
  if(host.startsWith(".") && host.length>1) {
    const prefix=dns.slice(0,-host.length);
    return dns.endsWith(host) && !!prefix && (!f.singleLabelSubdomains || !prefix.includes("."));
  }
  if(!f.wildcards || !dns.includes("*")) return false;
  const [first="",...labels]=dns.split(".");
  if(labels.length<2 || labels.some(l=>!l || !/^[a-z0-9-]+$/.test(l) || l.startsWith("-") || l.endsWith("-"))) return false;
  const tail="."+labels.join(".");
  if(!host.endsWith(tail)) return false;
  const left=host.slice(0,-tail.length);
  if(!left || left.startsWith("-") || left.endsWith("-")) return false;
  if(first==="*") return f.multiLabelWildcards?/^[a-z0-9.-]+$/.test(left):/^[a-z0-9-]+$/.test(left);
  if(!f.partialWildcards || first.startsWith("xn--") || left.startsWith("xn--") || !/^[a-z0-9-]+$/.test(left)) return false;
  if(/^\*[a-z0-9-]+$/.test(first)) return left.endsWith(first.slice(1));
  return /^[a-z0-9-]+\*$/.test(first) && left.startsWith(first.slice(0,-1));
}
function emailKey(s:string) {
  const at=s.lastIndexOf("@");
  return at<0?s:s.slice(0,at)+fold(s.slice(at));
}
function address(s:string) {
  if(!s.includes("%")) {
    if(isIP(s)===4) return s;
    if(isIP(s)===6) return new SocketAddress({family:"ipv6",address:s}).address;
  }
  return undefined;
}
export function checkName(kind:Kind,value:string,options:unknown,subject:Name,extension?:BufferSource) {
  expect(kind,value,"string");
  const f=flags(options);
  const entries=extension?AsnParser.parse(extension,SubjectAlternativeName):[];
  if(kind==="ip") {
    const ip=address(value);
    if(!ip) invalid();
    return entries.some(e=>e.iPAddress!==undefined && address(e.iPAddress)===ip)?value:undefined;
  }
  const input=value.endsWith("\0")?value.slice(0,-1):value;
  if(input.includes("\0")) invalid();
  const matches=(pattern:string)=>!pattern.includes("\0") && (kind==="name"?
    hostMatches(pattern,input,f):emailKey(pattern)===emailKey(input));
  let seen=false;
  for(const item of entries) {
    const pattern=kind==="name"?item.dNSName:item.rfc822Name;
    if(pattern===undefined) continue;
    seen=true;
    if(matches(pattern)) return kind==="name"?pattern:value;
  }
  if(f.subject==="never" || (seen && f.subject!=="always")) return;
  const oid=kind==="name"?"2.5.4.3":"1.2.840.113549.1.9.1";
  for(const rdn of subject) for(const item of rdn) {
    if(item.type!==oid || item.value.anyValue!==undefined) continue;
    const pattern=item.value.toString();
    if(matches(pattern)) return kind==="name"?pattern:value;
  }
}
