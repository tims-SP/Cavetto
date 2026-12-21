// Spec: docs/specs/node-compat.md
import {rpc} from "./bridge.cjs";
import {received} from "./argument-errors.ts";

type CredentialValue = number | string;
type CredentialName =
  | "setuid"
  | "seteuid"
  | "setgid"
  | "setegid"
  | "initgroups"
  | "setgroups";

type RpcResult =
  | null
  | {unknown: "User" | "Group"; value: string | number}
  | {code: string; errno: number; message: string};

function invalidArgType(name: string, value: unknown, expected: string): TypeError {
  return Object.assign(
    new TypeError(
      `The "${name}" argument must be ${expected}. Received ${received(value)}`
    ),
    {code: "ERR_INVALID_ARG_TYPE"}
  );
}

function outOfRange(name: string, value: number): RangeError {
  const formatted = Number.isInteger(value) && Math.abs(value) > 2 ** 32
    ? String(value).replace(/\B(?=(\d{3})+(?!\d))/g, "_")
    : String(value);
  const message =
    !Number.isInteger(value)
      ? `The value of "${name}" is out of range. It must be an integer. Received ${formatted}`
      : `The value of "${name}" is out of range. It must be >= 0 && <= 4294967295. Received ${formatted}`;
  return Object.assign(new RangeError(message), {code: "ERR_OUT_OF_RANGE"});
}

function validate(name: string, value: unknown): CredentialValue {
  if (typeof value === "string") return value;
  if (typeof value === "number") {
    if (!Number.isInteger(value) || value < 0 || value > 4294967295) {
      throw outOfRange(name, value);
    }
    return value;
  }
  throw invalidArgType(name, value, "one of type number or string");
}

function systemError(name: CredentialName, result: {code: string; errno: number; message: string}): Error {
  return Object.assign(new Error(result.message), {
    code: result.code,
    errno: result.errno,
    syscall: name,
  });
}

function unknownCredential(result: {unknown: "User" | "Group"; value: string | number}): Error {
  return Object.assign(
    new Error(`${result.unknown} identifier does not exist: ${String(result.value)}`),
    {code: "ERR_UNKNOWN_CREDENTIAL"}
  );
}

function run(name: CredentialName, values: CredentialValue[]): undefined {
  const result = rpc("process_credential", name, values) as RpcResult;
  if (result === null) return undefined;
  if ("unknown" in result) throw unknownCredential(result);
  throw systemError(name, result);
}

export function credentials() {
  return {
    setuid(id: unknown) { return run("setuid", [validate("id", id)]); },
    seteuid(id: unknown) { return run("seteuid", [validate("id", id)]); },
    setgid(id: unknown) { return run("setgid", [validate("id", id)]); },
    setegid(id: unknown) { return run("setegid", [validate("id", id)]); },
    initgroups(user: unknown, extraGroup: unknown) {
      return run("initgroups", [
        validate("user", user),
        validate("extraGroup", extraGroup),
      ]);
    },

    setgroups(groups: unknown) {
      if (!Array.isArray(groups)) {
        throw invalidArgType("groups", groups, "an instance of Array");
      }
      const values: CredentialValue[] = new Array(groups.length);
      for (let index = 0; index < groups.length; index += 1) {
        const value = validate(`groups[${index}]`, groups[index]);
        if (Object.is(value, -0)) {
          throw Object.assign(
            new Error("Group identifier does not exist: -0"),
            {code: "ERR_UNKNOWN_CREDENTIAL"}
          );
        }
        values[index] = value;
      }
      return run("setgroups", values);
    },
  };
}
