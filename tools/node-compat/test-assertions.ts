// Spec: docs/specs/node-compat.md
import {assertionExpression} from "./assert-location.mts";
import {getDiagnosticFrames} from "./call-sites.ts";
import {strict as assert} from "node:assert";
import {MockFunctionContext,invalid,integer} from "./test-mock.ts";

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
  assert.ok(history.length>=n,`Expected mock function to have been called at least ${n} times, but it was called ${history.length} times`);
  assert.deepStrictEqual(history[n-1]?.arguments,args,`Expected call ${n} of mock function to have been called with: ${String(args)}`);
}
const matchers = {
  called(fn:unknown) { assert.ok(calls(fn).length,"Expected mock function to have been called"); },
  callCount(fn:unknown,count:number) {
    const actual=calls(fn).length;
    integer(count,"count",0);
    assert.strictEqual(actual,count,`Expected mock function to have been called ${count} times, but it was called ${actual} times`);
  },
  nthCalledWith,
  lastCalledWith(fn:unknown,...args:unknown[]) {
    const n=calls(fn).length;
    assert.ok(n,"Expected mock function to have been called");
    nthCalledWith(fn,n,...args);
  },
};

type Serializer = (value:unknown)=>unknown;
type SnapshotOptions = {serializers?:Serializer[]};
let defaults:Serializer[] = [value=>JSON.stringify(value,null,2)];
let resolveFile:(path:string|undefined)=>string|undefined = file=>file && file+".snapshot";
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
function serialize(value:unknown,opts:SnapshotOptions) {
  if (!opts || typeof opts!=="object" || Array.isArray(opts)) invalid("options","of type object",opts);
  const {serializers=defaults}=opts;
  validateSerializers(serializers,"options.serializers");
  try { return serializers.reduce<unknown>((v,fn)=>fn(v),value); }
  catch (cause) { return state("Cannot serialize snapshot",undefined,cause); }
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

// Diagnostic reads use the same application-scoped file API as snapshots.
// A missing source file or mapping must not replace the original exception.
function failedExpression() {
  try {
    const frame=getDiagnosticFrames().find(item=>typeof item.scriptName==="string" && item.scriptName.startsWith("/"));
    if (!frame) return;
    const fs=process.getBuiltinModule("fs");
    const stat=fs.statSync(frame.scriptName,{throwIfNoEntry:false});
    if (!stat?.isFile() || stat.size>512*1024) return;
    return assertionExpression(fs.readFileSync(frame.scriptName,"utf8"),frame.lineNumber,frame.columnNumber);
  } catch { return; }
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
      const file=resolveFile(ctx.filePath);
      if (typeof file!=="string") state("Invalid snapshot path",file);
      const encoded=String(serialize(value,opts)).replaceAll("\\","\\\\").replaceAll("`","\\`").replaceAll("${","\\${");
      const key=JSON.stringify([file,ctx.fullName]);
      const n=(counts.get(key)??0)+1;
      counts.set(key,n);
      assert.strictEqual("\n"+encoded+"\n",lookup(file,ctx.fullName+" "+n));
    },
    fileSnapshot(value:unknown,file:string,opts:SnapshotOptions={}) {
      if (typeof file!=="string") invalid("path","of type string",file);
      assert.strictEqual(serialize(value,opts),read(file));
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
