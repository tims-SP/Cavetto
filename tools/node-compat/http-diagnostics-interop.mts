// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-http1-diag-"));
const probe = join(dir,"http1-diag.cjs");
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
  const dc=process.getBuiltinModule("diagnostics_channel");
  const observed={status:"PASS",order:[],identities:[],closed:[]};
  function fail(error) { report({status:"FAIL",error:String(error)}); }
  let serverReq=null,serverRes=null,clientReq=null,clientRes=null;
  const subs=[];
  function sub(name,fn){subs.push([name,fn]);dc.subscribe(name,fn);}
  const clientOrder=[];
  const serverOrder=[];
  sub("http.client.request.created",msg=>{
    clientReq=msg.request;
    clientOrder.push(["http.client.request.created"]);
  });
  sub("http.client.request.start",msg=>{
    if(msg.request!==clientReq) return;
    clientOrder.push(["http.client.request.start"]);
  });
  sub("http.client.response.finish",msg=>{
    if(msg.request!==clientReq) return;
    clientRes=msg.response;
    clientOrder.push(["http.client.response.finish"]);
  });
  sub("http.server.response.created",msg=>{
    serverReq=msg.request;
    serverRes=msg.response;
    serverOrder.push(["http.server.response.created"]);
  });
  sub("http.server.request.start",msg=>{
    if(msg.request!==serverReq||msg.response!==serverRes) return;
    serverOrder.push(["http.server.request.start"]);
  });
  sub("http.server.response.finish",msg=>{
    if(msg.request!==serverReq||msg.response!==serverRes) return;
    serverOrder.push(["http.server.response.finish"]);
  });
  const server=http.createServer((req,res)=>{
    if(serverReq!==req||serverRes!==res) fail(new Error("server identity mismatch"));
    setTimeout(()=>{
      res.end("done");
    },1);
  });
  server.on("error",fail);
  server.listen(0,"127.0.0.1",()=>{
    const port=server.address().port;
    const req=http.request({host:"127.0.0.1",port,path:"/",method:"GET",agent:false});
    req.on("error",fail);
    req.on("response",res=>{
      if(clientRes!==res) fail(new Error("client response identity mismatch"));
      res.resume();
      req.once("close",()=>{
        const clientRequest=req;
        const identities=[
          clientRequest===clientReq,
          clientRes!==null,
          serverReq!==null,
          serverRes!==null,
        ];
        server.close(()=>{
          const channels=[
            "http.client.request.created",
            "http.client.request.start",
            "http.client.response.finish",
            "http.server.response.created",
            "http.server.request.start",
            "http.server.response.finish",
          ];
          const unsubscribed=channels.map(name=>{
            for(const [n,fn] of subs) if(n===name) dc.unsubscribe(name,fn);
            return dc.channel(name).hasSubscribers===false;
          });
          observed.order=[clientOrder,serverOrder];
          observed.identities=identities;
          observed.closed=[
            ["client",clientRequest.destroyed,clientRequest.finished],
            ["server",serverRes.writableEnded,serverRes.writableFinished],
          ];
          observed.unsubscribed=unsubscribed;
          report(observed);
        });
      });
    });
    req.end();
  });
}`;
type Packet = {status:string;order:unknown[];identities:unknown;closed:unknown[];unsubscribed?:unknown};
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
  assert.deepEqual(ref.order[0],[
    ["http.client.request.created"],
    ["http.client.request.start"],
    ["http.client.response.finish"],
  ]);
  assert.deepEqual(ref.order[1],[
    ["http.server.response.created"],
    ["http.server.request.start"],
    ["http.server.response.finish"],
  ]);
  assert.deepEqual(ref.identities,[true,true,true,true]);
  assert.deepEqual(ref.unsubscribed,[true,true,true,true,true,true]);
  assert.equal(ref.closed.length,2);
  assert.deepEqual(ref.closed[0],["client",true,true]);
  assert.deepEqual(ref.closed[1],["server",true,true]);
  const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({...actual,reference:true}));
} finally { rmSync(dir,{recursive:true,force:true}); }
