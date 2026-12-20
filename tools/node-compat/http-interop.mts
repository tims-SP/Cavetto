// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-http-"));
const probe = join(dir,"http.cjs");
const script = String.raw`{
  const report = value => {
    const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
    } else console.log("result="+json);
  };
  const http = process.getBuiltinModule("http");
  const {AsyncLocalStorage} = process.getBuiltinModule("async_hooks");
  const scope = new AsyncLocalStorage();
  const agent = new http.Agent({keepAlive:true,maxSockets:1});
  const requests = [];
  const replies = [];
  const sockets = new Set();
  const server = http.createServer((req,res)=>{
    req.resume();
    req.on("end",()=>{
      requests.push([req.method,req.trailers["x-check"],req.trailersDistinct["x-check"]]);
      res.writeProcessing();
      res.setHeader("Trailer","X-Out");
      res.addTrailers({"X-Out":"sent"});
      res.end("done");
    });
  });
  function send() {
    return new Promise((resolve,reject)=>{
      const info = [];
      const req = http.request({host:"127.0.0.1",port:server.address().port,agent,method:"POST",
        headers:{Trailer:"X-Check",TE:"trailers",Connection:"keep-alive, TE"}},res=>{
        let body = "";
        res.on("data",chunk=>body+=chunk);
        res.on("error",reject);
        res.on("end",()=>{
          replies.push([scope.getStore(),info,req.reusedSocket,body,res.trailers["x-out"],res.trailersDistinct["x-out"]]);
          setImmediate(resolve);
        });
      });
      req.on("error",reject);
      req.on("socket",socket=>sockets.add(socket));
      req.on("information",i=>info.push(i.statusCode));
      req.addTrailers({"X-Check":"done"});
      req.end("hi");
    });
  }
  server.listen(0,"127.0.0.1",async ()=>{
    let packet;
    try {
      await scope.run("first",send);
      await scope.run("second",send);
      packet = {status:"PASS",requests,replies,sockets:sockets.size};
    } catch (error) {
      packet = {status:"FAIL",message:String(error),stack:error.stack};
    } finally {
      server.closeIdleConnections();
      agent.destroy();
      server.close(()=>report(packet));
    }
  });
}`;
type Packet = {status:string,sockets:number,requests:unknown[],replies:unknown[]};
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
  const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.equal(ref.sockets,1);
  assert.equal(ref.replies.length,2);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify(actual));
} finally { rmSync(dir,{recursive:true,force:true}); }
