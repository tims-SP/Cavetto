// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-fs-watch-recursive-"));
const probe = join(dir,"fs-recursive-watch.cjs");
const script = String.raw`{
  let reported=false;
  const report = value => {
    if(reported) throw Error(JSON.stringify(value));
    reported=true;
    const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
    } else console.log("result="+json);
  };
  const fs=process.getBuiltinModule("fs");
  const path=process.getBuiltinModule("path");
  const {setTimeout:wait}=process.getBuiltinModule("timers/promises");
  const root=fs.mkdtempSync(path.resolve("cavetto-fs-watch-"));
  const observed={status:"PASS",counts:[],events:[],missingRoot:null};
  const fail=error=>report({status:"FAIL",error:String(error&&error.stack||error)});
  const count=()=>process.getActiveResourcesInfo().filter(type=>type==="FSEventWrap").length;
  const watchUntil=(target,expected)=>new Promise((resolve,reject)=>{
    const events=[];
    const watcher=fs.watch(target,{recursive:true});
    const timer=setTimeout(()=>{watcher.close();reject(Error("missing "+expected+" in "+JSON.stringify(events)));},3000);
    watcher.on("error",error=>{clearTimeout(timer);reject(error);});
    watcher.on("change",(eventType,filename)=>{
      events.push(eventType+" "+(filename??""));
      if(events.includes(expected)){clearTimeout(timer);watcher.close();resolve(events);}
    });
  });
(async()=>{
    try {
      const sub=path.join(root,"sub");
      const nested=path.join(sub,"nested.txt");
      const nestedRel=path.join("sub","nested.txt");
      const b=path.join(sub,"b.txt");
      const link=path.join(root,"link");
      const extra=path.join(root,"extra");
      const extraFile=path.join(extra,"x.txt");
      const gone=path.join(root,"gone.txt");
      fs.mkdirSync(sub,{recursive:true});
      fs.writeFileSync(nested,"x");
      fs.writeFileSync(b,"x");
      fs.writeFileSync(gone,"x");
      fs.symlinkSync(b,link);
      const before=count();
      const watcher=fs.watch(root,{recursive:true});
      observed.counts.push(count()-before);
      watcher.unref();
      observed.counts.push(count()-before);
      watcher.ref();
      observed.counts.push(count()-before);
      const order=[];
      watcher.on("close",()=>order.push("close"));
      watcher.close();
      watcher.close();
      order.push("returned");
      observed.order=order;
      observed.counts.push(count()-before);
      await wait(50);
      observed.counts.push(count()-before);
      async function check(target,expected,change) {
        const ready=watchUntil(target,expected);
        await wait(60);
        change();
        const events=await ready;
        observed.events.push(events.at(-1));
      }
      await check(root,"change "+nestedRel,()=>{
        fs.writeFileSync(nested+".new","replace");
        fs.renameSync(nested+".new",nested);
      });
      await check(root,"change "+nestedRel,()=>fs.appendFileSync(nested,"more"));
      await check(root,"rename link",()=>fs.appendFileSync(b,"more"));
      fs.mkdirSync(extra);
      fs.writeFileSync(extraFile,"x");
      await check(extra,"rename ",()=>fs.rmSync(extra,{recursive:true}));
      await check(gone,"rename ",()=>fs.unlinkSync(gone));
      try {fs.watch(extra,{recursive:true}).close();}
      catch(error) {observed.missingRoot=[error.code,error.syscall];}
      await wait(50);
      observed.counts.push(count()-before);
      report(observed);
    } catch(error) { fail(error); }
  })();
}`;
function run(cmd:string, args:string[]) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:20000,
    env:{...process.env, BENCH_DENY:"1", BENCH_APP_FILES:"1"}});
  const output = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status === 0 && output, r.error?.message ?? (r.stdout+r.stderr).slice(0,1200));
  const packet = JSON.parse(JSON.parse(output).payload);
  assert.equal(packet.status, "PASS", output.slice(0,600));
  return packet;
}
try {
  writeFileSync(probe,script);
  const ref = run(process.execPath,[probe]);
  const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(ref,{status:"PASS",counts:[3,0,3,3,0,0],events:[
    "change sub/nested.txt","change sub/nested.txt","rename link","rename ","rename "],
    missingRoot:["ENOENT","stat"],order:["close","returned"]});
  assert.deepEqual(actual,ref);
  const recovery = spawnSync(process.execPath,[join(import.meta.dirname,"fs-watch-recovery-interop.mts"),resolve(executable)],{encoding:"utf8",timeout:45000});
  assert.ok(recovery.status===0,recovery.error?.message??(recovery.stdout+recovery.stderr).slice(0,2400));
  const recovered = JSON.parse(recovery.stdout);
  assert.equal(recovered.status,"PASS");
  assert.equal(recovered.remaining,0);
  console.log(JSON.stringify(actual));
} finally { rmSync(dir,{recursive:true,force:true}); }
