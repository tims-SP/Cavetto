// Spec: docs/specs/node-compat.md
import {inspect} from "node:util";
import {diffEntries} from "./myers-diff.ts";

type Input = string | readonly string[];
type Entry = [0 | 1 | -1, string];
function validate(input:Input,name:string) {
  function check(value:unknown,field:string) {
    if(typeof value==="string") return;
    const received=value==null ? String(value) : typeof value==="object" && value.constructor?.name ?
      "an instance of "+value.constructor.name : typeof value==="function" ? "function "+value.name :
        "type "+typeof value+" ("+inspect(value)+")";
    throw Object.assign(new TypeError('The "'+field+'" argument must be of type string. Received '+received),
      {code:"ERR_INVALID_ARG_TYPE"});
  }
  if(!Array.isArray(input)) return check(input,name);
  for(let i=0;i<input.length;i++) check(input[i],name+"["+i+"]");
}

export function diff(actual:Input,expected:Input):Entry[] {
  if(actual===expected) return [];
  validate(actual,"actual");
  validate(expected,"expected");
  const result=diffEntries(actual,expected);
  if(result===undefined) throw new TypeError("Cannot convert undefined or null to object");
  return result;
}
