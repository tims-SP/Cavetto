// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";
import {isByteArray} from "./buffer-read.ts";
import {taskSync} from "./bridge.cjs";

function encoding(name: string) {
  switch (String(name).toLowerCase()) {
    case "utf-8": case "utf8": return "utf8";
    case "ucs2": case "ucs-2": case "utf16le": case "utf-16le": return "utf16le";
    case "binary": case "latin1": return "latin1";
    case "ascii": return "ascii";
    default: return "";
  }
}

export function transcode(source: Uint8Array, from: string, to: string) {
  if (!isByteArray(source)) {
    const description = 'The "source" argument must be an instance of Buffer or Uint8Array. Received ';
    throw Object.assign(new TypeError(description + received(source)), {code:"ERR_INVALID_ARG_TYPE"});
  }
  if (!source.length) return Buffer.alloc(0);
  try {
    return Buffer.from(taskSync("buffer.transcode",[encoding(from),encoding(to)],source));
  } catch (error) {
    const code = (error as NodeJS.ErrnoException).code;
    if (code !== "U_ILLEGAL_ARGUMENT_ERROR" && code !== "U_INVALID_CHAR_FOUND") throw error;
    throw Object.assign(new Error("Unable to transcode Buffer ["+code+"]"),{code,errno:code === "U_INVALID_CHAR_FOUND" ? 10 : 1});
  }
}
