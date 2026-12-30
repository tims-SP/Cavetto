// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";

const hex=Array.from({length:256},(_,i)=>i.toString(16).padStart(2,"0"));
const now=Date.now;
export function uuidGenerator(randomBytes:(n:number)=>Uint8Array) {
  // Each realm owns its entropy pool. Never pass the pool to a user callback.
  let pool:Uint8Array|undefined;
  let next=0;
  function generate(version:4|7,opts:unknown) {
    if(opts!==undefined && (typeof opts!=="object"||opts===null||Array.isArray(opts))) {
      throw Object.assign(new TypeError('The "options" argument must be of type object. Received '+received(opts)),{code:"ERR_INVALID_ARG_TYPE"});
    }
    const {disableEntropyCache=false}=(opts??{__proto__:null}) as {disableEntropyCache?:unknown};
    if(typeof disableEntropyCache!=="boolean") {
      throw Object.assign(new TypeError('The "options.disableEntropyCache" property must be of type boolean. Received '+received(disableEntropyCache)),{code:"ERR_INVALID_ARG_TYPE"});
    }
    let bytes:Uint8Array,offset=0;
    if(disableEntropyCache) bytes=randomBytes(16);
    else {
      if(!pool||next===pool.length) {pool=randomBytes(128*16);next=0}
      bytes=pool;offset=next;next+=16;
    }
    if(version===7) {
      let ms=now();
      for(let i=5;i>=0;i--){bytes[offset+i]=ms&255;ms=Math.floor(ms/256)}
    }
    bytes[offset+6]=(bytes[offset+6]!&15)|(version<<4);
    bytes[offset+8]=(bytes[offset+8]!&63)|128;
    let out="";
    for(let i=0;i<16;i++){
      if(i===4||i===6||i===8||i===10)out+="-";
      out+=hex[bytes[offset+i]!]!;
    }
    return out;
  }
  function randomUUID(options?:unknown){return generate(4,options)}
  function randomUUIDv7(options?:unknown){return generate(7,options)}
  return {randomUUID,randomUUIDv7};
}
