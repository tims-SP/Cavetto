// Spec: docs/specs/node-compat.md
import {isValidHeaderValue,validateHeaderValue} from "./http-headers.ts";

// These bits are also passed to the native HTTP/1 listener.
export const HTTPParser=Object.freeze({
  kLenientHeaderValueRelaxed:1<<10,
  kLenientTransferEncoding:1<<3,
});

export function validationFlags(options:{httpValidation?:string;insecureHTTPParser?:boolean}) {
  const {httpValidation:mode,insecureHTTPParser:insecure}=options;
  if(mode!==undefined && (insecure!==undefined || !["strict","relaxed","insecure"].includes(mode))) {
    throw Object.assign(new TypeError("Invalid httpValidation option"),{code:"ERR_INVALID_ARG_VALUE"});
  }
  if(insecure || mode==="insecure") return HTTPParser.kLenientHeaderValueRelaxed|HTTPParser.kLenientTransferEncoding;
  return mode==="relaxed" ? HTTPParser.kLenientHeaderValueRelaxed : 0;
}

export function checkField(flags:number,name:string,value:unknown) {
  if((flags & HTTPParser.kLenientHeaderValueRelaxed) &&
      !/^(?:host|content-length|transfer-encoding|connection|te|trailer|upgrade|expect)$/i.test(name) &&
      isValidHeaderValue(value,{httpValidation:"relaxed"})) return;
  validateHeaderValue(name,value);
}
