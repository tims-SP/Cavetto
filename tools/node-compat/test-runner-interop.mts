// Spec: docs/specs/node-compat.md
// Run one identical script on Node 24 and SpiderMonkey, with independent private files.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-test-runner-"));
const probe=join(dir,"runner.cjs");
const script=String.raw`{
  const test=process.getBuiltinModule("node:test");
  const assert=process.getBuiltinModule("assert").strict;
  const fs=process.getBuiltinModule("fs");
  const log=[];
  const tick=String.fromCharCode(96);
  const obj={count:1, read(n){return this.count+n;}};
  const original=obj.read;
  fs.writeFileSync("plain.txt","plain");
  fs.writeFileSync("fixture.snapshot","exports["+tick+"snap 1"+tick+"] = "+tick+"\n42\n"+tick+";\n");
  test.snapshot.setResolveSnapshotPath(()=>"fixture.snapshot");
  test("snap",t=>{
    t.plan(2);
    t.assert.snapshot(42);
    t.assert.fileSnapshot("plain","plain.txt",{serializers:[v=>v]});
    log.push("snap");
  });
  test("parent",async t=>{
    t.plan(2);
    await t.test("scoped",child=>{
      const fn=child.mock.method(obj,"read",()=>99,{times:2});
      fn.mock.mockImplementationOnce(()=>11);
      assert.equal(obj.read(1),11);
      assert.equal(obj.read(2),99);
      assert.equal(obj.read,original);
      child.assert.called(fn);
      child.assert.callCount(fn,2);
      child.assert.nthCalledWith(fn,1,1);
      child.assert.lastCalledWith(fn,2);
      const p=child.mock.property(obj,"count",4);
      assert.equal(obj.count,4);
      obj.count=5;
      assert.equal(p.mock.accessCount(),2);
      log.push("scoped");
    });
    t.assert.strictEqual(obj.count,1);
    log.push("restored");
  });
  test.expectFailure("throws",()=>{
    log.push("expected");
    throw new Error("intentional failure");
  });
  test.expectFailure("wrong assertion count",t=>{
    t.plan(2);
    t.assert.ok(true);
  });
  test("plan",t=>{
    t.plan(1,{wait:1000});
    setTimeout(()=>{t.assert.ok(true);log.push("wait");},5);
  });
  test("result",()=>{
    assert.equal(process.exitCode??0,0);
    assert.deepEqual(log,["snap","scoped","restored","expected","wait"]);
    const output=JSON.stringify({status:"PASS",log});
    if (typeof cavettoEmit==="function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",output],["insert",1,2,null]]));
    } else console.log("result="+output);
  });
}`;
try {
  writeFileSync(probe,script);
  function run(cmd:string,args:string[]) {
    const r=spawnSync(cmd,args,{cwd:dir,encoding:"utf8",timeout:15000,env:{...process.env,BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
    const output=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
    assert.ok(r.status===0 && output, r.error?.message ?? (r.stdout+r.stderr).slice(0,1000));
    return JSON.parse(output) as {status:string;log:string[]};
  }
  const reference=run(process.execPath,[probe]);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.equal(reference.status,"PASS");
  assert.deepEqual(actual,reference);
  console.log(JSON.stringify(actual));
} finally { rmSync(dir,{recursive:true,force:true}); }
