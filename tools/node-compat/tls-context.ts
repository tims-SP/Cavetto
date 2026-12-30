// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {rpc} from "./bridge.cjs";
import {received} from "./argument-errors.ts";
import {alpnWire} from "./alpn.ts";

type Options=Record<string,unknown>;
type Inventory={suites:string[];compression:string[]};

// rustls reports IANA identifiers. Node uses the IANA form for TLS 1.3
// and conventional short names for TLS 1.2.
function suiteName(id:string) {
  if(id.startsWith("TLS13_")) return id.replace("TLS13_","TLS_");
  return id.replace(/^TLS_/,"").replace("_WITH_","_").replace(/AES_(128|256)/,"AES$1")
    .replace("CHACHA20_POLY1305_SHA256","CHACHA20_POLY1305").replaceAll("_","-");
}
export function cipherInfo(id?:string) {
  if(!id) return undefined;
  return {name:suiteName(id),standardName:id.replace(/^TLS13_/,"TLS_"),
    version:id.startsWith("TLS13_")?"TLSv1.3":"TLSv1.2"};
}

// Applications can name an installed identity. Only the host installs keys.
// The digest of a validated identity is remembered so a SecureContext created
// from the same key/cert pair can be registered with addContext().
const identityDigests=new WeakMap<object,string>();
function identityDigest(input:unknown,createHash:typeof import("node:crypto").createHash) {
  if(typeof input!=="string" && !(input instanceof Uint8Array)) return null;
  return createHash("sha256").update(input).digest("hex");
}
export function serverOptions(options:Options,createHash:typeof import("node:crypto").createHash) {
  if(!options?.key && !options?.cert && !options?.pfx) return options;
  const denied=()=>Object.assign(new Error("TLS identity must be installed by the host"),{code:"EACCES"});
  const certDigest=identityDigest(options.cert,createHash);
  const keyDigest=identityDigest(options.key,createHash);
  if(options.pfx || certDigest===null || keyDigest===null) throw denied();
  const digest=certDigest+":"+keyDigest;
  if(!rpc("tls_identity",digest)) throw denied();
  const {key,cert,...rest}=options;
  return rest;
}
// Digest of the identity carried by a server options object, if any.
export function serverIdentity(options:Options) {
  return identityDigests.get(options) ?? contextIdentity(createSecureContext(options));
}

export function inventory({suites,compression}:Inventory) {
  const names=suites.map(suiteName);
  const sorted=names.map(name=>name.toLowerCase()).sort();
  return {
    DEFAULT_CIPHERS:names.join(":"),
    getCiphers:()=>sorted.slice(),
    getCertificateCompressionAlgorithms:()=>compression.map(name=>name.toLowerCase()),
    CLIENT_RENEG_LIMIT:3,CLIENT_RENEG_WINDOW:600,DEFAULT_ECDH_CURVE:"auto",
    DEFAULT_MIN_VERSION:"TLSv1.2",DEFAULT_MAX_VERSION:"TLSv1.3",
  };
}

function invalid(name:string,type:string,value:unknown):never {
  const label=name.includes(".")?"property":"argument";
  throw Object.assign(new TypeError('The "'+name+'" '+label+' must be '+type+'. Received '+received(value)),
    {code:"ERR_INVALID_ARG_TYPE"});
}
function fail(code:string,message:string):never {
  throw Object.assign(new TypeError(message),{code});
}
const protocols=["TLSv1","TLSv1.1","TLSv1.2","TLSv1.3"];
function versions({minVersion,maxVersion,secureProtocol,secureOptions}:Options) {
  for(const [kind,value] of [["minimum",minVersion],["maximum",maxVersion]] as const) {
    if(value==null) continue;
    if(secureProtocol) fail("ERR_TLS_PROTOCOL_VERSION_CONFLICT",
      'TLS protocol version "'+String(value)+'" conflicts with secureProtocol "'+String(secureProtocol)+'"');
    if(typeof value!=="string" || !protocols.includes(value))
      fail("ERR_TLS_INVALID_PROTOCOL_VERSION",JSON.stringify(value)+" is not a valid "+kind+" TLS protocol version");
  }
  if(secureProtocol!=null && typeof secureProtocol!=="string")
    invalid("secureProtocol","of type string",secureProtocol);
  if(secureProtocol && !/^(?:TLS|TLSv1(?:_[12])?|SSLv23)(?:_server|_client)?_method$/.test(String(secureProtocol)))
    fail("ERR_TLS_INVALID_PROTOCOL_METHOD","Unknown method: "+String(secureProtocol));
  if(secureOptions!=null && typeof secureOptions!=="number") invalid("secureOptions","of type number",secureOptions);
}
export function validate(options:Options,server=false) {
  versions(options);
  for(const key of ["ciphers","passphrase","ecdhCurve","sigalgs"]) {
    const value=options[key];
    if(value!=null && typeof value!=="string") invalid("options."+key,"of type string",value);
  }
  const {sessionTimeout,ticketKeys,handshakeTimeout}=options;
  if(server && handshakeTimeout!=null && typeof handshakeTimeout!=="number")
    invalid("options.handshakeTimeout","of type number",handshakeTimeout);
  if(sessionTimeout!=null) {
    if(typeof sessionTimeout!=="number") invalid("options.sessionTimeout","of type number",sessionTimeout);
    if(!Number.isInteger(sessionTimeout) || sessionTimeout<0 || sessionTimeout>2147483647) {
      const range=Number.isInteger(sessionTimeout)?">= 0 && <= 2147483647":"an integer";
      throw Object.assign(new RangeError('The value of "options.sessionTimeout" is out of range. It must be '+range+". Received "+sessionTimeout),{code:"ERR_OUT_OF_RANGE"});
    }
  }
  if(server ? ticketKeys : ticketKeys!=null) {
    if(!ArrayBuffer.isView(ticketKeys)) invalid("options.ticketKeys","an instance of Buffer, TypedArray, or DataView",ticketKeys);
    if(ticketKeys.byteLength!==48) fail("ERR_INVALID_ARG_VALUE","The property 'options.ticketKeys' must be exactly 48 bytes. Received "+ticketKeys.byteLength);
  }
  return alpnWire(options.ALPNProtocols);
}

function copyCA(input:unknown):string {
  if(typeof input==="string") return input;
  if(ArrayBuffer.isView(input))
    return Buffer.from(new Uint8Array(input.buffer,input.byteOffset,input.byteLength)).toString("utf8");
  return invalid("options.ca","of type string or an instance of Buffer, TypedArray, or DataView",input);
}

// Do not expose the CA material as enumerable fields of a context wrapper.
const authorities=new WeakMap<object,string|string[]|undefined>();
class SecureContext {
  readonly context=Object.freeze({});
  constructor(secureProtocol?:string,secureOptions?:number,minVersion?:string,maxVersion?:string) {
    versions({secureProtocol,secureOptions,minVersion,maxVersion});
    authorities.set(this,undefined);
  }
}
const Constructor=new Proxy(SecureContext,{apply(target,_receiver,args) {return Reflect.construct(target,args);}});
Object.defineProperty(SecureContext.prototype,"constructor",{value:Constructor});
export {Constructor as SecureContext};
export function createSecureContext(options:Options={}) {
  validate(options);
  const result=new SecureContext();
  if(options.ca!=null) authorities.set(result,Array.isArray(options.ca)?options.ca.map(copyCA):copyCA(options.ca));
  if(options.key!=null || options.cert!=null) {
    const {createHash}=require("./crypto.cjs") as typeof import("node:crypto");
    const certDigest=identityDigest(options.cert,createHash);
    const keyDigest=identityDigest(options.key,createHash);
    if(certDigest!==null && keyDigest!==null) identityDigests.set(result,certDigest+":"+keyDigest);
  }
  return result;
}
// Digest of the identity carried by a SecureContext, if any.
export function contextIdentity(context:object) {
  return identityDigests.get(context);
}
export function clientOptions(options:Options) {
  if("checkServerIdentity" in options && typeof options.checkServerIdentity!=="function")
    invalid("options.checkServerIdentity","of type function",options.checkServerIdentity);
  const context=options.secureContext;
  if(context==null) {
    versions(options);
    return options;
  }
  if(typeof context!=="object" || !authorities.has(context))
    invalid("options.secureContext","an instance of SecureContext",context);
  return {...options,ca:authorities.get(context)};
}
