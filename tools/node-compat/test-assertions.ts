// Spec: docs/specs/node-compat.md
import {failedExpression} from "./assert-ok.ts";
import {strict as assert} from "node:assert";
import {inspect, types} from "node:util";
import {MockFunctionContext,invalid,integer} from "./test-mock.ts";

export type Expectation = {match?:object|undefined; label?:unknown};
export function expectation(value:boolean|string|object|undefined):Expectation|undefined {
  if (value === undefined || value === false) return;
  if (typeof value === "string") return {label:value};
  if (typeof value === "function" || types.isRegExp(value)) return {match:value};
  if (!value || typeof value !== "object") return {};
  const keys = Object.keys(value);
  if (!keys.length) {
    throw Object.assign(new TypeError("The property 'options.expectFailure' must not be an empty object"),
      {code:"ERR_INVALID_ARG_VALUE"});
  }
  if (keys.every(key => key === "match" || key === "label")) {
    const {match,label} = value as Expectation;
    return {match,label};
  }
  return {match:value};
}

export type Failure = {error: unknown};
export function failureFor(message: string, failureType = "testCodeFailure", source?: ErrorOptions) {
  return Object.assign(new Error(message, source ?? {cause: message}), {code: "ERR_TEST_FAILURE", failureType});
}

// A matched expected failure still exposes the original error to teardown.
// Rendering a thrown value must never prevent the remaining hooks from running.
export function contextError({error}: Failure): Error {
  let message = "test code failed";
  try {
    if (error instanceof Error && "code" in error && error.code === "ERR_TEST_FAILURE" && "failureType" in error) {
      return error;
    }
    const value = (error as {message?: unknown} | null)?.message ?? error;
    message = typeof value === "string" ? value : inspect(value, {customInspect: false});
  } catch { /* A thrown proxy may reject property access. */ }
  return failureFor(message, "testCodeFailure", {cause: error});
}

const checkThrown = assert.throws;
export function validateFailure(expected:Expectation, failure:Failure|undefined):Failure|undefined {
  if (!failure) {
    return {error: failureFor("test was expected to fail but passed", "expectedFailure")};
  }
  try {
    const {match} = expected;
    if (match === undefined) return;
    // Reuse assert's predicate, constructor, RegExp and property matching.
    checkThrown(() => { throw failure.error; },match);
  } catch (cause) {
    return {error: failureFor("The test failed, but the error did not match the expected validation",
      "testCodeFailure", {cause})};
  }
}

type Assertion = (...args:unknown[])=>unknown;
const custom = new Map<string,Assertion>();
export const assertions = {
  register(name:string, fn:Assertion) {
    if (typeof name!=="string") invalid("name","of type string",name);
    if (typeof fn!=="function") invalid("fn","of type function",fn);
    custom.set(name,fn);
  },
};

function calls(fn:unknown) {
  const ctx = typeof fn==="function" && Reflect.get(fn,"mock");
  if (!(ctx instanceof MockFunctionContext)) invalid("mock","a mock function",fn);
  return ctx.calls;
}
function nthCalledWith(fn:unknown,n:number,...args:unknown[]) {
  integer(n,"n",1);
  const history=calls(fn);
  if (history.length<n) throw new assert.AssertionError({
    actual:history.length,
    expected:n,
    operator:"nthCalledWith",
    message:`Expected mock function to have been called at least ${n} times, but it was called ${history.length} times`,
  });
  assert.deepStrictEqual(history[n-1]?.arguments,args,`Expected call ${n} of mock function to have been called with:`);
}
const matchers = {
  called(fn:unknown) {
    const actual=calls(fn).length;
    if (actual===0) throw new assert.AssertionError({
      actual:0,
      expected:undefined,
      operator:"called",
      message:"Expected mock function to have been called",
    });
  },
  callCount(fn:unknown,count:number) {
    const actual=calls(fn).length;
    integer(count,"count",0);
    if (actual!==count) throw new assert.AssertionError({
      actual,
      expected:count,
      operator:"callCount",
      message:`Expected mock function to have been called ${count} times, but it was called ${actual} times`,
    });
  },
  nthCalledWith,
  lastCalledWith(fn:unknown,...args:unknown[]) {
    const n=calls(fn).length;
    if (n===0) throw new assert.AssertionError({
      actual:0,
      expected:undefined,
      operator:"lastCalledWith",
      message:"Expected mock function to have been called",
    });
    nthCalledWith(fn,n,...args);
  },
};

type Serializer = (value:unknown)=>unknown;
type SnapshotOptions = {serializers?:Serializer[]};
let defaults:Serializer[] = [value=>JSON.stringify(value,null,2)];
let resolveFile:(path:string|undefined)=>string|undefined = file=>typeof file==="string" ? file+".snapshot" : file;
const counts = new Map<string,number>();
function validateSerializers(fns:Serializer[],name:string) {
  if (!Array.isArray(fns)) invalid(name,"an instance of Array",fns);
  for (let i=0;i<fns.length;i++) if (typeof fns[i]!=="function") invalid(name+"["+i+"]","of type function",fns[i]);
}
export const snapshot = {
  setDefaultSnapshotSerializers(fns:Serializer[]) {
    validateSerializers(fns,"serializers");
    defaults=fns.slice();
  },
  setResolveSnapshotPath(fn:typeof resolveFile) {
    if (typeof fn!=="function") invalid("fn","of type function",fn);
    resolveFile=fn;
  },
};
function state(message:string,filename:unknown,cause?:unknown):never {
  throw Object.assign(new Error(message,{cause}),{code:"ERR_INVALID_STATE",filename});
}
function read(file:string) {
  try { return process.getBuiltinModule("fs").readFileSync(file,"utf8"); }
  catch (error) { return state(`Cannot read snapshot file '${file}.'`,file,error); }
}
function snapshotSerializers(opts:SnapshotOptions) {
  if (!opts || typeof opts!=="object" || Array.isArray(opts)) invalid("options","of type object",opts);
  const {serializers=defaults}=opts;
  validateSerializers(serializers,"options.serializers");
  return serializers;
}
function serialize(input:unknown,serializers:Serializer[],escape:boolean) {
  try {
    let value=input;
    for (let i=0;i<serializers.length;i++) {
      const fn=serializers[i]!;
      value=fn(value);
    }
    if (!escape) return value;
    const encoded=String(value).replaceAll("\\","\\\\").replaceAll("`","\\`").replaceAll("${","\\${");
    return "\n"+encoded+"\n";
  } catch (cause) {
    throw Object.assign(new Error("Invalid state: The provided serializers did not generate a string."),{code:"ERR_INVALID_STATE",input,cause});
  }
}
// Parse only the literal assignment format emitted by Node. Never run the
// snapshot as a script, even when a resolver returns a user-selected path.
function lookup(file:string,id:string) {
  const text=read(file);
  const entry=/\s*exports\[`((?:\\[\s\S]|[^`\\])*)`\] = `((?:\\[\s\S]|[^`\\])*)`;\s*/y;
  const key=JSON.stringify(id).slice(1,-1).replaceAll("`","\\`").replaceAll("${","\\${");
  let expected:string|undefined;
  while (entry.lastIndex<text.length) {
    const match=entry.exec(text);
    if (!match) state("Invalid snapshot format",file);
    if (match[1]===key) expected=match[2];
  }
  if (expected===undefined) state(`Snapshot '${id}' not found in '${file}.'`,file);
  return expected;
}

export function createAssertions(ctx:{fullName:string;filePath:string|undefined},count:()=>void) {
  const methods:Record<string,Assertion>=Object.create(null);
  const handlers={
    ...assert,...matchers,
    ok(...args:unknown[]) {
      try { return Reflect.apply(assert.ok,assert,args); }
      catch (error) {
        if (args.length && args[1]===undefined && error instanceof assert.AssertionError) {
          error.generatedMessage=true;
          const expression=failedExpression();
          if (expression) error.message="The expression evaluated to a falsy value:\n\n  "+expression+"\n";
        }
        throw error;
      }
    },
    snapshot(value:unknown,opts:SnapshotOptions={}) {
      const serializers=snapshotSerializers(opts);
      const file=resolveFile(ctx.filePath);
      if (typeof file!=="string") throw Object.assign(new Error("Invalid state: Invalid snapshot filename."),{code:"ERR_INVALID_STATE",filename:file});
      const encoded=serialize(value,serializers,true);
      const key=JSON.stringify([file,ctx.fullName]);
      const n=(counts.get(key)??0)+1;
      counts.set(key,n);
      assert.strictEqual(encoded,lookup(file,ctx.fullName+" "+n));
    },
    fileSnapshot(value:unknown,file:string,opts:SnapshotOptions={}) {
      if (typeof file!=="string") invalid("path","of type string",file);
      assert.strictEqual(serialize(value,snapshotSerializers(opts),false),read(file));
    },
  };
  const skip=["AssertionError","CallTracker","strict","Assert","options"];
  for (const [name,fn] of Object.entries(handlers)) {
    if (typeof fn==="function" && !skip.includes(name)) {
      methods[name]=(...args)=>{count();return Reflect.apply(fn,assert,args);};
    }
  }
  for (const [name,fn] of custom) methods[name]=(...args)=>{count();return Reflect.apply(fn,ctx,args);};
  return methods;
}
