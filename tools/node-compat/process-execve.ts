// Spec: docs/specs/node-compat.md
import {channel} from "./diagnostics.ts";
import {inspect as formatValue} from "node:util";
import {received} from "./argument-errors.ts";
import {rpc} from "./bridge.cjs";

let warned = false;
const ch = channel("process.execve");
const invalidMsg = "must be an object with string keys and values without null bytes";

function invalidArgType(name: string, value: unknown, expected: string): TypeError {
  return Object.assign(
    new TypeError(`The "${name}" argument must be ${expected}. Received ${received(value)}`),
    {code: "ERR_INVALID_ARG_TYPE"},
  );
}

// The bundled inspector emits JSON escapes for control characters. Node
// prints a NUL as a hex escape. Preserve escaped literal backslashes.
function inspect(value: unknown) {
  return formatValue(value).replace(/(\\\\)|\\u0000/g, (part, escaped) => escaped ? part : "\\x00");
}

function hasNullByte(value: string): boolean {
  return value.includes("\u0000");
}

export function execve(execPath: unknown, args: unknown = [], env: unknown = process.env): never {
  if (!warned) {
    warned = true;
    process.emitWarning("process.execve is an experimental feature and might change at any time", "ExperimentalWarning");
  }
  if (typeof execPath !== "string") {
    throw invalidArgType("execPath", execPath, "of type string");
  }
  if (hasNullByte(execPath)) {
    throw Object.assign(
      new TypeError(`The argument 'execPath' must be a string without null bytes. Received ${inspect(execPath)}`),
      {code: "ERR_INVALID_ARG_VALUE"},
    );
  }

  if (!Array.isArray(args)) {
    throw invalidArgType("args", args, "an instance of Array");
  }

  const argsArray: string[] = [];
  for (let i = 0; i < args.length; i++) {
    const value = args[i];
    if (typeof value !== "string" || hasNullByte(value)) {
      throw Object.assign(
        new TypeError(`The argument 'args[${i}]' must be a string without null bytes. Received ${inspect(value)}`),
        {code: "ERR_INVALID_ARG_VALUE"},
      );
    }
    argsArray.push(value);
  }

  if (env === null || typeof env !== "object" || Array.isArray(env)) {
    throw invalidArgType("env", env, "of type object");
  }

  const envArray: string[] = [];
  for (const key of Object.keys(env)) {
    const value = (env as Record<string, unknown>)[key];
    if (typeof value !== "string" || hasNullByte(key) || hasNullByte(value)) {
      throw Object.assign(
        new TypeError(`The argument 'env' ${invalidMsg}. Received ${inspect(env)}`),
        {code: "ERR_INVALID_ARG_VALUE"},
      );
    }
    envArray.push(`${key}=${value}`);
  }

  if (ch.hasSubscribers) ch.publish({execPath, args, env: envArray.slice()});
  try {
    rpc("process_execve", execPath, argsArray, envArray);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "EACCES") throw error;
    throw Object.assign(
      new Error("Access to this API has been restricted. Use --allow-child-process to manage permissions."),
      {code: "ERR_ACCESS_DENIED", permission: "ChildProcess", resource: execPath},
    );
  }
  throw new Error("process_execve returned");
}
Object.defineProperty(execve,"name",{value:"execve",configurable:true});
