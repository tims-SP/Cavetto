// Spec: docs/specs/node-compat.md
import assert from "node:assert";
import {inspect} from "node:util";

function simple(value:unknown) {
  return value === null || (typeof value!=="object" && typeof value!=="function");
}

export function installStrictMessages(): void {
  const keys = ["strictEqual", "deepStrictEqual", "partialDeepStrictEqual"] as const;
  for (const key of keys) {
    const original = assert[key];
    const handler: ProxyHandler<typeof original> & {__proto__:null} = {
      __proto__: null,
      apply(target, receiver, args) {
        // CallTracker users may override ArrayIteratorPrototype.next.
        const actual=args[0], expected=args[1], customMessage=args[2];
        const callArgs = typeof customMessage === "string" ? [actual, expected] : args;
        try {
          return Reflect.apply(target, receiver, callArgs);
        } catch (err) {
          if (
            err instanceof assert.AssertionError && err !== customMessage && err.generatedMessage &&
            Object.is(err.actual, actual) &&
            Object.is(err.expected, expected) &&
            err.operator === key
          ) {
            let message = err.message;
            if (key === "partialDeepStrictEqual") {
              message = new assert.AssertionError({
                actual,
                expected,
                operator: "deepStrictEqual",
              }).message.replace(
                "Expected values to be strictly deep-equal:",
                "Expected values to be partially and strictly deep-equal:",
              );
            }
            if (simple(actual) && simple(expected) && (actual!==0 || expected!==0)) {
              const left=inspect(actual), right=inspect(expected);
              if (left!==right && left.length+right.length<=16)
                message=message.split("\n",1)[0]+"\n\n"+left+" !== "+right;
            }
            if (actual instanceof RegExp && expected instanceof RegExp)
              message=message.replace(/\n +\^\n?$/, "");
            if (!message.endsWith("\n")) message += "\n";
            let generatedMessage = true;
            if (typeof customMessage === "string" && customMessage.length > 0) {
              const rest = message.slice(message.indexOf("\n"));
              message = customMessage + rest;
              generatedMessage = false;
            }
            Object.assign(err, { message, generatedMessage, diff: "simple" });
          }
          throw err;
        }
      },
    };
    const wrapped = new Proxy(original,handler);
    Object.assign(assert, {[key]:wrapped});
    Object.assign(assert.strict, {[key]:wrapped});
  }
  Object.assign(assert.strict,{equal:assert.strictEqual,deepEqual:assert.deepStrictEqual});
}
