// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-http1-accept-"));
const probe = join(dir,"http1-accept.cjs");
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
  const http=process.getBuiltinModule("http");
  const net=process.getBuiltinModule("net");
  const trace=[];
  let pair=0,count=0,closed=0;
  const server=http.createServer((req,res)=>{
    if(req.headers["x-probe"]==="second") trace.push(count-2*pair);
    res.end("ok");
  });
  function finish(){ server.close(()=>report({status:"PASS",connections:trace})); }
  function nextPair(){
    closed=0;
    const port=server.address().port;
    const first=net.connect(port,"127.0.0.1");
    first.on("error",()=>{});
    first.once("connect",()=>{
      first.write("GET / HTTP/1.1\r\nHost: x\r\n");
      const second=net.connect(port,"127.0.0.1");
      second.on("error",e=>fail(e));
      second.once("connect",()=>{
        second.write("GET / HTTP/1.1\r\nHost: x\r\nX-Probe: second\r\nConnection: close\r\n\r\n");
      });
      second.once("end",()=>{ first.destroy(); });
      second.resume();
    });
  }
  function fail(e){report({status:"FAIL",error:String(e)})}
  server.on("connection",s=>{
    count++;
    s.on("error",()=>{});
    s.once("close",()=>{
      if(++closed===2){
        pair++;
        if(pair===12)finish();else nextPair();
      }
    });
  });
  server.on("error",fail);
  server.listen(0,"127.0.0.1",nextPair);
}`;
type Packet = {status:string;connections:number[]};
function run(cmd:string, args:string[]) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:15000,
    env:{...process.env, BENCH_DENY:"1", BENCH_OFFICIAL_LISTEN:"1"}});
  const output = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status === 0 && output, r.error?.message ?? (r.stdout+r.stderr).slice(0,1200));
  const packet = JSON.parse(JSON.parse(output).payload) as Packet;
  assert.equal(packet.status, "PASS", output.slice(0,600));
  return packet;
}
try {
  writeFileSync(probe,script);
  const ref = run(process.execPath,[probe]);
  assert.deepEqual(ref.connections,Array(12).fill(2));
  const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({...actual,reference:true}));
} finally { rmSync(dir,{recursive:true,force:true}); }
