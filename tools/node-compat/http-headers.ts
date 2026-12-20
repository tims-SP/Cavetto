// Spec: docs/specs/node-compat.md
import {validateHeaderValue as validate} from "./vendor/gjsify-http/validators.ts";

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
  validate(name,value === undefined ? undefined : String(value));
}
