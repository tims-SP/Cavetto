// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-http2-diag-"));
const probe = join(dir,"http2-diag.cjs");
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
  const dc=process.getBuiltinModule("diagnostics_channel");
  const observed={status:"PASS",order:[],identities:[],bodies:[],closed:[]};
  function fail(error) { report({status:"FAIL",error:String(error)}); }
  let clientStream=null,serverStream=null;
  const subs=[];
  function sub(name,fn){subs.push([name,fn]);dc.subscribe(name,fn);}
  const sides=["client","server"].map(side=>{
    const order=[],streams=[];
    for(const event of ["created","start","finish","close"]){
      sub("http2."+side+".stream."+event,({stream})=>{
        streams.push(stream);
        order.push(event);
        if(event==="close") observed.closed.push([side,stream.closed,stream.destroyed,stream.rstCode]);
      });
    }
    return {order,streams};
  });
  sub("http2.client.stream.bodyChunkSent",msg=>{
    if(msg.stream!==clientStream) return;
    const parts=msg.data;
    observed.bodies.push(["client",msg.writev===true,Array.isArray(parts)?parts.length:-1,
      Array.isArray(parts)?parts.map(p=>Buffer.isBuffer(p.chunk)?p.chunk.toString("latin1"):String(p.chunk)).join(""):"",
      Array.isArray(parts)?parts.map(p=>p.encoding).join(","):""]);
  });
  const server=h2.createServer();
  server.on("stream",(stream)=>{
    serverStream=stream;
    stream.on("error",fail);
    const chunks=[];
    stream.on("data",chunk=>chunks.push(chunk));
    stream.on("end",()=>{
      observed.bodies.push(["server",Buffer.concat(chunks).toString("latin1")]);
      stream.respond({":status":200});
      stream.end();
    });
  });
  server.listen(0,()=>{
    const port=server.address().port;
    const client=h2.connect("http://localhost:"+port);
    client.on("error",fail);
    server.on("error",fail);
    const stream=client.request({":method":"POST",":path":"/"});
    clientStream=stream;
    stream.on("error",fail);
    stream.write("héllo","latin1");
    stream.write(Buffer.from("foo"));
    stream.write(Buffer.from("bar"));
    stream.end();
    stream.resume();
    stream.on("close",()=>{
      client.close();
      server.close(()=>{
        for(const [name,fn] of subs) dc.unsubscribe(name,fn);
        observed.order=sides.map(side=>side.order);
        observed.identities=sides.map(({streams},i)=>streams.every(x=>x===[clientStream,serverStream][i]));
        observed.closed.sort();
        report(observed);
      });
    });
  });
}`;
const canceled=String.raw`{
  const h2=process.getBuiltinModule("http2");
  const dc=process.getBuiltinModule("diagnostics_channel");
  const server=h2.createServer();
  server.on("stream",()=>{throw Error("canceled request reached server")});
  server.listen(0,()=>{
    const client=h2.connect("http://localhost:"+server.address().port);
    const controller=new AbortController();
    const reason=new Error("cancel");
    controller.abort(reason);
    const events=[];
    let created;
    dc.subscribe("http2.client.stream.created",({stream})=>{
      created=stream;
      events.push(["created",stream.destroyed,stream.closed,stream.rstCode]);
    });
    const req=client.request({}, {signal:controller.signal});
    events.push(["return",req===created,req.destroyed,req.closed,req.rstCode]);
    req.once("error",error=>{
      events.push(["error",error.code,error.name,error.cause===reason]);
      client.close();
      server.close(()=>{
        const value={status:"PASS",events};
        const json=JSON.stringify({status:"PASS",payload:JSON.stringify(value)});
        if(typeof cavettoEmit==="function"){
          cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
        }else console.log("result="+json);
      });
    });
  });
}`;
type Packet = {status:string;order:unknown;identities:unknown;bodies:unknown;closed:unknown};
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
  assert.deepEqual(ref.order,Array.from({length:2},()=>["created","start","finish","close"]));
  assert.deepEqual(ref.identities,[true,true]);
  assert.deepEqual(ref.bodies,[["client",true,3,"héllofoobar","latin1,buffer,buffer"],["server","héllofoobar"]]);
  assert.deepEqual(ref.closed,[["client",true,false,0],["server",true,false,0]]);
  assert.deepEqual(actual,ref);
  writeFileSync(probe,canceled);
  const aborted=run(process.execPath,[probe]);
  assert.deepEqual(aborted,{status:"PASS",events:[
    ["created",true,true,8],["return",true,true,true,8],["error","ABORT_ERR","AbortError",true],
  ]});
  assert.deepEqual(run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app2")]),aborted);
  console.log(JSON.stringify({...actual,aborted}));
} finally { rmSync(dir,{recursive:true,force:true}); }

