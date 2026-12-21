// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-http2-concurrent-"));
const probe = join(dir,"http2-concurrent.cjs");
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
  const h2=process.getBuiltinModule("http2");
  const observed={status:"PASS",streams:[],error:null};
  function fail(error){ report({status:"FAIL",error:String(error)}); }
  const server=h2.createServer();
  server.on("error",fail);
  server.on("stream",(stream,headers)=>{
    const path=headers[":path"];
    stream.on("error",fail);
    if(path==="/post"&&headers[":method"]==="POST"){
      const chunks=[];
      stream.on("data",chunk=>chunks.push(chunk));
      stream.on("end",()=>{
        stream.respond({":status":201});
        stream.end(Buffer.concat(chunks));
      });
      return;
    }
    stream.respond({":status":200});
    stream.end("ok:"+path);
  });
  server.listen(0,"127.0.0.1",()=>{
    const port=server.address().port;
    const client=h2.connect("http://127.0.0.1:"+port);
    client.on("error",fail);
    let pending=0;
    const done=()=>{
      if(++pending!==3) return;
      try {
        const bad=client.request({":unknown":"x"});
        bad.on("error",fail);
        fail("accepted invalid pseudoheader");
      } catch(e) { observed.error=e.code; }
      client.close();
      server.close(()=>report(observed));
    };
    for(const path of ["/post","/a","/b"]){
      const stream=client.request({":method":path==="/post"?"POST":"GET",":path":path});
      stream.on("error",fail);
      const order=[];
      observed.streams.push([path,order]);
      let body="";
      stream.on("response",headers=>order.push(headers[":status"]));
      stream.on("data",chunk=>{body+=chunk.toString("latin1");});
      stream.on("end",()=>order.push(body,"end"));
      stream.on("close",()=>{order.push("close");done();});
      if(path==="/post"){
        stream.write("héllo","latin1");
        stream.write(Buffer.from("foo"));
        stream.end("bar");
      }
    }
  });
}`;
function run(cmd:string, args:string[]) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:15000,
    env:{...process.env, BENCH_DENY:"1", BENCH_OFFICIAL_LISTEN:"1"}});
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
  assert.deepEqual(ref,{
    status:"PASS",error:"ERR_HTTP2_INVALID_PSEUDOHEADER",
    streams:[["/post",[201,"héllofoobar","end","close"]],["/a",[200,"ok:/a","end","close"]],["/b",[200,"ok:/b","end","close"]]]
  });
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify(actual));
} finally { rmSync(dir,{recursive:true,force:true}); }
