// Spec: docs/specs/node-compat.md
import assert from "node:assert";
import {inspect} from "node:util";

type Equal = (a: unknown, b: unknown) => boolean;

function render(value: unknown, seen: Set<object>): string {
  if (!(value instanceof Error)) return inspect(value, {compact: false, breakLength: 0, depth: 10, sorted: true});
  if (seen.has(value)) return "[Circular]";
  seen.add(value);
  try {
    let out = `[${value.name}: ${value.message}]`;
    if (Object.hasOwn(value, "cause")) {
      out += ` {\n  [cause]: ${render(value.cause, seen).replace(/\n/g, "\n  ")}\n}`;
    }
    return out;
  } finally {
    seen.delete(value);
  }
}

function compareErrors(a: Error, b: Error, equal: Equal, seen: Map<object, object>): boolean {
  if (seen.has(b)) return seen.get(b) === a;
  seen.set(b, a);
  try {
    if (!equal(a, b)) return false;
    const hasA = Object.hasOwn(a, "cause");
    const hasB = Object.hasOwn(b, "cause");
    if (hasA !== hasB) return false;
    if (hasA) {
      const ca = a.cause, cb = b.cause;
      const ok = ca instanceof Error && cb instanceof Error
        ? compareErrors(ca, cb, equal, seen)
        : equal(ca, cb);
      if (!ok) return false;
    }
    if (a instanceof AggregateError || b instanceof AggregateError) {
      const ea = (a as AggregateError).errors, eb = (b as AggregateError).errors;
      if (!Array.isArray(ea) || !Array.isArray(eb) || ea.length !== eb.length) return false;
      for (let i = 0; i < ea.length; i++) {
        const x = ea[i], y = eb[i];
        if (!(x instanceof Error && y instanceof Error
          ? compareErrors(x, y, equal, seen)
          : equal(x, y))) return false;
      }
    }
    return true;
  } finally {
    seen.delete(b);
  }
}

function formatMessage(actual: unknown, expected: unknown): string {
  const a = render(actual, new Set());
  const b = render(expected, new Set());
  const al = a.split("\n"), bl = b.split("\n");
  let prefix = 0, suffix = 0;
  while (prefix < al.length && prefix < bl.length && al[prefix] === bl[prefix]) prefix++;
  while (suffix < al.length - prefix && suffix < bl.length - prefix &&
         al[al.length - 1 - suffix] === bl[bl.length - 1 - suffix]) suffix++;
  const lines: string[] = [];
  for (let i = 0; i < prefix; i++) lines.push("  " + al[i]);
  for (let i = prefix; i < al.length - suffix; i++) lines.push("+ " + al[i]);
  for (let i = prefix; i < bl.length - suffix; i++) lines.push("- " + bl[i]);
  for (let i = al.length - suffix; i < al.length; i++) lines.push("  " + al[i]);
  return "Expected values to be strictly deep-equal:\n+ actual - expected\n\n" + lines.join("\n") + "\n";
}

export function installErrorAssertions(equal: Equal): Equal {
  const enhanced: Equal = (a, b) => {
    if (a instanceof Error && b instanceof Error) {
      return compareErrors(a, b, equal, new Map());
    }
    return equal(a, b);
  };

  function wrap(original: typeof assert.deepStrictEqual, positive: boolean) {
    return function (this: unknown, ...args: unknown[]) {
      const [a,b,message] = args;
      if (!(a instanceof Error && b instanceof Error) ||
          !(Object.hasOwn(a,"cause") || Object.hasOwn(b,"cause") ||
            a instanceof AggregateError || b instanceof AggregateError)) {
        try { return Reflect.apply(original,this,args); }
        catch (error) {
          if (positive && error instanceof assert.AssertionError && error.generatedMessage &&
              error.message.startsWith("Expected values to be strictly deep-equal:\n") &&
              !error.message.endsWith("\n")) error.message += "\n";
          throw error;
        }
      }
      if (enhanced(a,b) === positive) return;
      if (message instanceof Error) throw message;
      const generated = message === undefined;
      const error = new assert.AssertionError({
        actual: a, expected: b,
        operator: positive ? "deepStrictEqual" : "notDeepStrictEqual",
        ...(generated && !positive ? {} : {message:generated ? formatMessage(a,b) : String(message)}),
      });
      error.generatedMessage = generated;
      throw error;
    };
  }
  const deepStrictEqual = wrap(assert.deepStrictEqual,true);
  const notDeepStrictEqual = wrap(assert.notDeepStrictEqual,false);
  for (const [name,method] of Object.entries({deepStrictEqual,notDeepStrictEqual})) {
    Object.defineProperties(method,{name:{value:name,configurable:true},length:{value:3,configurable:true}});
  }
  Object.assign(assert,{deepStrictEqual,notDeepStrictEqual});
  Object.assign(assert.strict,{deepStrictEqual,notDeepStrictEqual,deepEqual:deepStrictEqual,notDeepEqual:notDeepStrictEqual});
  return enhanced;
}
