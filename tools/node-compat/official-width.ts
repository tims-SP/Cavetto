// Spec: docs/specs/node-compat.md
import {stripVTControlCharacters} from "./util-text.ts";
import {columns} from "./readline-display.ts";

export function getStringWidth(value: string): number {
  if (typeof value !== "string") {
    throw Object.assign(new TypeError('The "str" argument must be of type string. Received ' +
      (value === null ? "null" : typeof value)), {code: "ERR_INVALID_ARG_TYPE"});
  }
  const stripped = stripVTControlCharacters(value)
    .replace(/\p{Cc}/gu, "");
  return columns(stripped);
}

export {stripVTControlCharacters};
