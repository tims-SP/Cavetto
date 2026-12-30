// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";

export function moduleError(code:string, message:string) {
  const Kind = code === "ERR_MODULE_NOT_FOUND" || code === "ERR_INVALID_PACKAGE_CONFIG" ||
    code === "ERR_INVALID_PACKAGE_TARGET" ? Error : TypeError;
  const error = Object.assign(new Kind(message), {code});
  Object.defineProperty(error, "toString", {configurable:true, writable:true,
    value() {return this.name+" ["+this.code+"]: "+this.message;}});
  return error;
}

export function invalidType(name:string, type:string, value:unknown) {
  const subject = name.includes(".") ? "property" : "argument";
  return moduleError("ERR_INVALID_ARG_TYPE",
    'The "' + name + '" ' + subject + ' must be of type ' + type + '. Received ' + received(value));
}
