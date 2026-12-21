// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0")
  throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-assert-ok-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`const results=[];const test=process.getBuiltinModule("node:test");
for (const [name,run] of [
  ["generic",t=>{t.assert.ok(1 === 2)}],
  ["explicit",t=>{t.assert.ok(false,"boom")}],
]) {
  test(name,t=>{
    try { run(t); results.push({name,unexpected:"no-throw"}); }
    catch (error) {
      const {message,code,actual,expected,operator,generatedMessage,name:errorName}=error;
      results.push({name,errorName,message,code,actual,expected,operator,generatedMessage});
    }
  });
}
test("result",()=>{
  const packet=JSON.stringify({status:"PASS",payload:JSON.stringify(results)});
  if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",packet],["insert",1,2,null]]));
  else console.log("result="+packet);
});`;
type Result = {name:string;errorName:string;message:string;code:string;actual:unknown;expected:unknown;operator:string;generatedMessage:boolean};
function run(cmd:string,args:string[],source:boolean) {
  // The native launcher embeds the same source in its private filesystem.
  // Reserve one line in both scripts so the caller coordinates agree.
  const prefix=source?'process.getBuiltinModule("fs").mkdirSync("/app",{recursive:true});process.getBuiltinModule("fs").writeFileSync("/app/index.js",'+JSON.stringify("\n"+script)+');':"";
  writeFileSync(probe,prefix+"\n"+script);
  const r=spawnSync(cmd,args,{cwd:dir,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const out=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && out,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  const results=JSON.parse(JSON.parse(out).payload) as Result[];
  assert.equal(results.length,2);
  return results;
}
try {
  const ref=run(process.execPath,[probe],false);
  const byName = (results:Result[],name:string) => {
    const item = results.find(r=>r.name===name);
    assert.ok(item, JSON.stringify(results));
    return item;
  };
  assert.equal(byName(ref,"generic").message,"The expression evaluated to a falsy value:\n\n  t.assert.ok(1 === 2)\n");
  assert.equal(byName(ref,"generic").generatedMessage,true);
  assert.equal(byName(ref,"explicit").message,"boom");
  assert.equal(byName(ref,"explicit").generatedMessage,false);
  for (const item of ref) {
    assert.equal(item.errorName,"AssertionError");
    assert.equal(item.code,"ERR_ASSERTION");
    assert.equal(item.actual,false);
    assert.equal(item.expected,true);
    assert.equal(item.operator,"==");
  }
  const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],true);
  assert.deepEqual(actual,ref);
  const fallback=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"missing")],false);
  // Missing guest files are a host-specific fallback. Node retains its own
  // source even if a script unlinks itself after startup.
  assert.deepEqual(byName(fallback,"explicit"),byName(ref,"explicit"));
  assert.deepEqual(byName(fallback,"generic"),{...byName(ref,"generic"),message:"false == true"});
  console.log(JSON.stringify({status:"PASS",fallback:true,results:actual.map(r=>r.name)}));
} finally { rmSync(dir,{recursive:true,force:true}); }
