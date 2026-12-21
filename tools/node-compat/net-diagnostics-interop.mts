// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-net-diag-"));
const probe = join(dir,"net-diag.cjs");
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
  const fail = error => report({status:"FAIL",error:String(error&&error.stack||error)});
  const net=process.getBuiltinModule("net");
  const dc=process.getBuiltinModule("diagnostics_channel");
  const observed={status:"PASS",listenOrder:[],socketEvents:[],identities:[],unsubscribe:[],closed:[],order:[]};
  const subscriptions=[];
  const subscribe=(name,fn)=>{subscriptions.push([name,fn]);dc.subscribe(name,fn);};
  const unsubscribeAll=()=>{
    for(const [name,fn] of subscriptions) dc.unsubscribe(name,fn);
    let remaining=0;
    for(const [name,fn] of subscriptions) if(dc.hasSubscribers(name)) remaining++;
    observed.unsubscribe.push(remaining);
  };
  let acceptedPeer=null;
  let connectSocket=null;
  let serverSocketEvent=null;
  let clientSocketEvent=null;
  const order=[];
  let listenCallbackCalled=false;
  const server=net.createServer(socket=>{
    acceptedPeer=socket;
    order.push("connection");
    socket.destroy();
  });
  server.on("error",fail);
  const tracing=dc.tracingChannel("net.server.listen");
  const subObj={
    asyncStart:({server:currentServer,options})=>{
      order.push("listen.asyncStart");
      observed.listenOrder.push(["asyncStart",currentServer===server,options&&options.port===0]);
    },
    asyncEnd:({server:currentServer})=>{
      order.push("listen.asyncEnd");
      observed.listenOrder.push(["asyncEnd",currentServer===server,listenCallbackCalled]);
    },
  };
  tracing.subscribe(subObj);
  subscribe("net.client.socket",msg=>{
    clientSocketEvent=msg.socket;
    ++socketEvents.client;
    order.push("net.client.socket");
  });
  subscribe("net.server.socket",msg=>{
    serverSocketEvent=msg.socket;
    ++socketEvents.server;
    order.push("net.server.socket");
  });
  const socketEvents={client:0,server:0};
  server.listen(0,()=>{
    listenCallbackCalled=true;
    order.push("listen.callback");
    observed.listenOrder.push(["callback"]);
    const port=server.address().port;
    const client=net.connect(port);
    connectSocket=client;
    order.push("connect");
    client.on("error",fail);
    client.on("connect",()=>{
      order.push("client.connect");
    });
    client.on("close",()=>{
      server.close(()=>{
        unsubscribeAll();
        tracing.unsubscribe(subObj);
        observed.order=[
          order.filter(name=>["net.client.socket","connect","client.connect"].includes(name)),
          order.filter(name=>["connection","net.server.socket"].includes(name)),
        ];
        observed.identities=[
          clientSocketEvent===connectSocket,
          serverSocketEvent===acceptedPeer,
          acceptedPeer!==null,
          connectSocket!==null,
          clientSocketEvent!==null,
          serverSocketEvent!==null,
        ];
        observed.socketEvents=[socketEvents.client,socketEvents.server];
        observed.closed=[
          ["client",client.closed,client.destroyed],
          ["server",server.listening],
        ];
        report(observed);
      });
    });
  });
}`;
function run(cmd:string, args:string[]) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:15000,
    env:{...process.env, BENCH_DENY:"1", BENCH_OFFICIAL_LISTEN:"1"}});
  const output = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status === 0 && output, r.error?.message ?? (r.stdout+r.stderr).slice(0,1200));
  const parsed = JSON.parse(output);
  const packet = JSON.parse(parsed.payload);
  assert.equal(packet.status, "PASS", output.slice(0,600));
  return {status:packet.status,listenOrder:packet.listenOrder,socketEvents:packet.socketEvents,
    identities:packet.identities,unsubscribe:packet.unsubscribe,closed:packet.closed,order:packet.order};
}
try {
  writeFileSync(probe,script);
  const ref = run(process.execPath,[probe]);
  const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(ref.listenOrder,[["asyncStart",true,true],["asyncEnd",true,false],["callback"]]);
  assert.deepEqual(ref.identities,[true,true,true,true,true,true]);
  assert.deepEqual(ref.socketEvents,[1,1]);
  assert.deepEqual(ref.unsubscribe,[0]);
  assert.deepEqual(ref.order,[["net.client.socket","connect","client.connect"],["connection","net.server.socket"]]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify(actual));
}finally{rmSync(dir,{recursive:true,force:true})}
