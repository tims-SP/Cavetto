// Spec: docs/specs/node-compat.md
import {diff} from "./util-diff.ts";
import assert from "node:assert";
import {inspect} from "node:util";

type Equal = (a: unknown, b: unknown) => boolean;

function render(value: unknown, seen: Set<object>): string {
  if (!(value instanceof Error)) return inspect(value, {
    compact:false, customInspect:false, breakLength:Infinity, depth:10,
    sorted:true, getters:true, maxArrayLength:Infinity,
  });
  if (seen.has(value)) return "[Circular]";
  seen.add(value);
  try {
    let out = `[${value.name}: ${value.message}]`;
    const props: string[] = [];
    const keys = Reflect.ownKeys(value).filter(key =>
      Object.prototype.propertyIsEnumerable.call(value, key));
    for (const key of keys) {
      const desc = Object.getOwnPropertyDescriptor(value, key);
      if (!desc) continue;
      const text = "value" in desc
        ? render(desc.value, seen)
        : desc.get ? "[Getter]" : desc.set ? "[Setter]" : "undefined";
      const label = typeof key === "symbol" ? String(key) :
        /^[a-zA-Z_]\w*$/.test(key) ? key : inspect(key, {
          compact:false, customInspect:false, breakLength:Infinity, depth:10,
          sorted:true, getters:true, maxArrayLength:Infinity,
        });
      props.push(`${label}: ${text.replace(/\n/g, "\n  ")}`);
    }
    if (Object.hasOwn(value, "cause") && !keys.includes("cause")) {
      props.push(`[cause]: ${render(value.cause, seen).replace(/\n/g, "\n  ")}`);
    }
    if (props.length) out += ` {\n  ${props.sort().join(",\n  ")}\n}`;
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

export function formatSequenceDiff(a: ArrayBufferView | unknown[],b: ArrayBufferView | unknown[]) {
  const left = render(a,new Set()).split("\n");
  const right = render(b,new Set()).split("\n");
  // A final element followed only on one side by an extra property
  // keeps its comma and is common context, not a value change.
  for (let i=0;i<Math.min(left.length,right.length);i++) {
    if (left[i] === right[i]+",") right[i] = left[i]!;
    if (right[i] === left[i]+",") left[i] = right[i]!;
  }
  const changes = diff(left,right);
  if (!changes.some(([op])=>op)) return;
  const lines: string[] = [];
  let skipped = false;
  for (let i=0; i<changes.length;) {
    const [op,text] = changes[i]!;
    if (op) {
      lines.push((op===1 ? "+ " : "- ")+text);
      i++;
      continue;
    }
    let j=i;
    while (j<changes.length && !changes[j]![0]) j++;
    const count=j-i;
    const last=j===changes.length;
    const keep=last ? Math.min(count,5) : count>7 ? 5 : count;
    for(let k=i;k<i+keep;k++) lines.push("  "+changes[k]![1]);
    if (!last && count>keep) {
      skipped=true;
      lines.push("...","  "+changes[j-1]![1]);
    }
    i=j;
  }
  return "Expected values to be strictly deep-equal:\n+ actual - expected"+
    (skipped ? "\n... Skipped lines" : "")+"\n\n"+lines.join("\n")+"\n";
}

// The pinned comparator predates Float16Array and compares its raw bytes.
// Loose equality treats the two signed zero encodings as equal.
function equalHalfFloats(a: unknown,b: unknown) {
  if (!ArrayBuffer.isView(a) || !ArrayBuffer.isView(b)) return false;
  const tag = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype),Symbol.toStringTag)!.get!;
  if (tag.call(a)!=="Float16Array" || tag.call(b)!=="Float16Array") return false;
  const left = a as unknown as ArrayLike<number>;
  const right = b as unknown as ArrayLike<number>;
  if (left.length!==right.length) return false;
  for (let i=0; i<left.length; i++) if (left[i]!==right[i]) return false;
  return [left,right].every(view=>Reflect.ownKeys(view).every(key=>
    typeof key==="string" && /^(0|[1-9]\d*)$/.test(key) && Number(key)<view.length ||
    !Object.prototype.propertyIsEnumerable.call(view,key)));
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
            a instanceof AggregateError || b instanceof AggregateError ||
            Reflect.ownKeys(a).some(k=>k!=="cause" && Object.prototype.propertyIsEnumerable.call(a,k)) ||
            Reflect.ownKeys(b).some(k=>k!=="cause" && Object.prototype.propertyIsEnumerable.call(b,k)))) {
        try { return Reflect.apply(original,this,args); }
        catch (error) {
          if (error === message) throw error;
          if (positive && error instanceof assert.AssertionError && error.generatedMessage &&
              ArrayBuffer.isView(a) && ArrayBuffer.isView(b) && !(a instanceof DataView || b instanceof DataView)) {
            if (error.operator !== "deepStrictEqual" || !Object.is(error.actual,a) || !Object.is(error.expected,b)) throw error;
            error.message = formatSequenceDiff(a,b) ?? error.message;
          }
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
        message: generated
          ? positive ? formatMessage(a,b) : 'Expected "actual" not to be strictly deep-equal to:\n\n'+render(a,new Set())+"\n"
          : String(message),
      });
      error.generatedMessage = generated;
      throw error;
    };
  }
  const throws = assert.throws;
  const handler: ProxyHandler<typeof throws> & {__proto__:null} = {
    __proto__:null,
    apply(target,receiver,args) {
      try { return Reflect.apply(target,receiver,args); }
      catch(error) {
        if (error !== args[2] && error !== args[1] && error instanceof assert.AssertionError &&
            error.generatedMessage && error.operator==="throws" && error.message.startsWith("Expected values to be strictly deep-equal:\n") &&
            !error.message.endsWith("\n")) error.message+="\n";
        throw error;
      }
    }
  };
  const wrappedThrows = new Proxy(throws,handler);
  Object.assign(assert,{throws:wrappedThrows});
  Object.assign(assert.strict,{throws:wrappedThrows});
  const loose = assert.deepEqual;
  const notLoose = assert.notDeepEqual;
  Object.assign(assert,{
    deepEqual(a:unknown,b:unknown,message?:string|Error) {
      if (equalHalfFloats(a,b)) return;
      try { return Reflect.apply(loose,this,arguments); }
      catch (error) {
        if (error !== message && error instanceof assert.AssertionError && error.generatedMessage &&
            error.operator === "deepEqual")
          error.message = error.message.replace("\n\nshould equal\n\n","\n\nshould loosely deep-equal\n\n");
        throw error;
      }
    },
    notDeepEqual(a:unknown,b:unknown,message?:string|Error) {
      try {
        if (!equalHalfFloats(a,b)) return Reflect.apply(notLoose,this,arguments);
        if (message instanceof Error) throw message;
        throw new assert.AssertionError({actual:a,expected:b,operator:"notDeepEqual",...(message===undefined?{}:{message})});
      } catch(error) {
        if (error instanceof assert.AssertionError && error.generatedMessage && message===undefined) {
          const left = render(a,new Set()), right = render(b,new Set());
          if (left!==right)
            error.message = "Expected values not to be loosely deep-equal:\n\n"+left+"\n\nshould not loosely deep-equal\n\n"+right;
        }
        throw error;
      }
    },
  });
  const deepStrictEqual = wrap(assert.deepStrictEqual,true);
  const notDeepStrictEqual = wrap(assert.notDeepStrictEqual,false);
  for (const [name,method] of Object.entries({deepStrictEqual,notDeepStrictEqual})) {
    Object.defineProperties(method,{name:{value:name,configurable:true},length:{value:3,configurable:true}});
  }
  Object.assign(assert,{deepStrictEqual,notDeepStrictEqual});
  Object.assign(assert.strict,{deepStrictEqual,notDeepStrictEqual,deepEqual:deepStrictEqual,notDeepEqual:notDeepStrictEqual});
  // Node 24 keeps short one-line negated values on the same line.
  for (const key of ["notStrictEqual","notDeepStrictEqual"] as const) {
    const original=assert[key];
    const handler: ProxyHandler<typeof original> & {__proto__:null} = {
      __proto__:null,
      apply(target,receiver,args) {
        try { return Reflect.apply(target,receiver,args); }
        catch(error) {
          if (error instanceof assert.AssertionError && error !== args[2] &&
              error.generatedMessage && error.operator===key) {
            error.message = error.message.replace(/^([^\n]+?:) ([^\n]{6,})$/, "$1\n\n$2");
          }
          throw error;
        }
      }
    };
    const method=new Proxy(original,handler);
    Object.assign(assert,{[key]:method});
    Object.assign(assert.strict,{[key]:method,[key==="notStrictEqual"?"notEqual":"notDeepEqual"]:method});
  }
  return enhanced;
}
