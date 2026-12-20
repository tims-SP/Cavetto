// Spec: docs/specs/node-compat.md
import assert from "node:assert";
import { inspect } from "node:util";

const original = assert.fail;

function fail(...args: unknown[]) {
  if (args.length <= 1) {
    const [message] = args;
    if (message instanceof Error) throw message;
    // Avoid inherited getter/setter keys when constructing the descriptor.
    const error = new Error(message == null ? "Failed" : String(message));
    Object.setPrototypeOf(error,assert.AssertionError.prototype);
    Object.defineProperty(error,"name",{__proto__:null,value:"AssertionError",writable:true,configurable:true} as PropertyDescriptor);
    Object.assign(error,{code:"ERR_ASSERTION",actual:message===null ? null : undefined,
      expected:undefined,operator:"fail",generatedMessage:!message});
    error.stack = `AssertionError [ERR_ASSERTION]: ${error.message}\n${error.stack ?? ""}`;
    throw error;
  }
  try {
    return Reflect.apply(original, assert, args);
  } catch (e) {
    if (e instanceof assert.AssertionError && e !== args[0]) {
      const message = e.message;
      const header = `AssertionError [ERR_ASSERTION]: ${message}`;
      if (!e.stack?.startsWith(header)) e.stack = header + "\n" + (e.stack ?? "");
      throw e;
    }
    throw e;
  }
}

function ifError(value: unknown) {
  if (value == null) return;
  let message: string;
  if (typeof value === "object" && "message" in value && typeof value.message === "string") {
    message = value.message || value.constructor?.name || "";
  } else {
    message = inspect(value);
  }
  const err = new assert.AssertionError({
    message: `ifError got unwanted exception: ${message}`,
    actual: value,
    expected: null,
    operator: "ifError"
  });
  err.stack = `AssertionError [ERR_ASSERTION]: ${err.message}\n${err.stack}`;
  const source = value instanceof Error && typeof value.stack === "string" ? value.stack : "";
  const frames = source.split("\n").filter((line) => /@.+:\d+:\d+$/.test(line));
  if (frames.length) err.stack += "\n" + frames.join("\n");
  throw err;
}

export function installFailureAssertions() {
  Object.assign(assert,{fail,ifError});
  Object.assign(assert.strict,{fail,ifError});
}
