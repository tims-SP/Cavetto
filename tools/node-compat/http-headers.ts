// Spec: docs/specs/node-compat.md
import {validateHeaderValue as validate} from "./vendor/gjsify-http/validators.ts";
import {METHODS as upstreamMethods} from "./vendor/gjsify-http/constants.ts";
export {STATUS_CODES} from "./vendor/gjsify-http/constants.ts";
export {validateHeaderName} from "./vendor/gjsify-http/validators.ts";
export const METHODS = [...upstreamMethods.filter(method => method !== "PRI"), "QUERY"].sort();
export const maxHeaderSize = 16384;

export function isValidHeaderName(name: unknown) {
  return typeof name === "string" && /^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/.test(name);
}
export function isValidHeaderValue(value: unknown, options: {httpValidation?: string} = {}) {
  if (options === null || typeof options !== "object" || Array.isArray(options)) {
    throw Object.assign(new TypeError("options must be an object"),{code:"ERR_INVALID_ARG_TYPE"});
  }
  const {httpValidation = "strict"} = options;
  if (httpValidation !== "strict" && httpValidation !== "relaxed") {
    throw Object.assign(new TypeError("Invalid options.httpValidation"),{code:"ERR_INVALID_ARG_VALUE"});
  }
  if (value === undefined || typeof value === "symbol") return false;
  const text = String(value);
  return httpValidation === "relaxed" ? !/[\0\n\r\u0100-\uffff]/.test(text) : !/[^\t\x20-\x7e\x80-\xff]/.test(text);
}

export function validateHeaderValue(name: string,value: unknown) {
  if (typeof value === "symbol") throw new TypeError("Cannot convert a Symbol value to a string");
  if (value === undefined) throw Object.assign(new TypeError('Invalid value "undefined" for header "'+name+'"'), {code:"ERR_HTTP_INVALID_HEADER_VALUE"});
  validate(name,value === undefined ? undefined : String(value));
}

// The distinct view retains every wire value, even for fields whose joined
// representation only exposes the first occurrence.
const singleton = new Set(["age","authorization","content-length","content-type","etag","expires",
  "from","host","if-modified-since","if-unmodified-since","last-modified","location","max-forwards",
  "proxy-authorization","referer","retry-after","server","user-agent"]);
export function distinct(raw:string[]) {
  const fields:Record<string,string[]> = Object.create(null);
  for (let i=0;i<raw.length;i+=2) (fields[raw[i]!.toLowerCase()] ??= []).push(raw[i+1]!);
  return fields;
}

export function joined(raw:string[], joinDuplicates=false) {
  return Object.fromEntries(Object.entries(distinct(raw)).map(([name,values])=>{
    if (name==="set-cookie") return [name,values];
    if (!joinDuplicates && singleton.has(name)) return [name,values[0]];
    return [name,values.join(name==="cookie" ? "; " : ", ")];
  }));
}

export function trailers(fields:Record<string,unknown> | [string, unknown][]) {
  const result:string[][] = [];
  for (const [name,value] of Array.isArray(fields) ? fields : Object.entries(fields)) {
    if (!isValidHeaderName(name)) throw Object.assign(
      new TypeError('Trailer name must be a valid HTTP token ["'+name+'"]'),{code:"ERR_INVALID_HTTP_TOKEN"});
    for (const part of Array.isArray(value) ? value : [value]) {
      if (!isValidHeaderValue(part)) throw Object.assign(
        new TypeError('Invalid character in trailer content ["'+name+'"]'),{code:"ERR_INVALID_CHAR"});
      result.push([name,String(part)]);
    }
  }
  return result;
}
