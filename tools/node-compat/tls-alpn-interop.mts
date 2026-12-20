// Spec: docs/specs/node-compat.md
// Compare ALPN selection and socket event timing on real loopback handshakes.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-alpn-"));
const probe=join(dir,"alpn.cjs");
const defaultCert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const defaultKeyPath=join(keys,"non-trusted-leaf-from-intermediate-key.pem");
const defaultCA=read(join(keys,"ca1-cert.pem"));
writeFileSync(probe,String.raw`{
  const tls=process.getBuiltinModule("tls");
  const {Buffer}=process.getBuiltinModule("buffer");
  const native=typeof cavettoEmit==="function";
  const cert=${JSON.stringify(defaultCert)};
  const key=${JSON.stringify(read(defaultKeyPath))};
  const ca=${JSON.stringify(defaultCA)};
  const fail=where=>e=>{throw new Error(where+": "+(e&&e.code||e&&e.message||e))};
  const finish=result=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  const pack=list=>Buffer.concat(list.map(n=>{const b=Buffer.alloc(n.length+1);b[0]=n.length;b.write(n,1);return b}));
  const cases=[
    {name:"overlap-server-pref",offer:["h2","http/1.1"],server:["http/1.1","h2"]},
    {name:"overlap-client-order",offer:["http/1.1","h2"],server:["h2","http/1.1"]},
    {name:"raw-buffer-input",offer:pack(["h2","http/1.1"]),server:["http/1.1","h2"]},
    {name:"single-h2",offer:["h2"],server:["http/1.1","h2"]},
    {name:"no-alpn-offer",offer:undefined,server:["h2","http/1.1"]},
    {name:"no-alpn-server",offer:["h2","http/1.1"],server:undefined},
    {name:"one-sided-server-only",offer:undefined,server:["h2"]},
    {name:"one-sided-client-only",offer:["h2"],server:undefined}
  ];
  const runCase=current=>new Promise((ok,no)=>{
    const serverEvents=[];
    const clientEvents=[];
    const serverOptions={cert,key};
    if(current.server) serverOptions.ALPNProtocols=current.server;
    const server=tls.createServer(serverOptions);
    server.on("error",no);
    server.on("secureConnection",s=>{
      s.on("error",fail("server socket"));
      serverEvents.push({event:"secureConnection",alpn:typeof s.alpnProtocol==="string"?s.alpnProtocol:false});
      s.on("secure",()=>serverEvents.push({event:"secure",alpn:typeof s.alpnProtocol==="string"?s.alpnProtocol:false}));
    });
    server.listen(0,"127.0.0.1",()=>{
      const clientOptions={host:"127.0.0.1",port:server.address().port,ca,servername:"localhost"};
      if(current.offer!==undefined) clientOptions.ALPNProtocols=current.offer;
      const client=tls.connect(clientOptions,()=>{
        clientEvents.push({event:"secureConnect",alpn:typeof client.alpnProtocol==="string"?client.alpnProtocol:false});
        client.on("secure",()=>clientEvents.push({event:"secure",alpn:typeof client.alpnProtocol==="string"?client.alpnProtocol:false}));
        client.resume();
        client.end();
      });
      client.on("error",no);
      client.on("close",()=>{
        server.close(()=>ok({name:current.name,server:serverEvents,client:clientEvents}));
      });
    });
  });
  (async()=>{
    try{
      const results=[];
      for(const current of cases) results.push(await runCase(current));
      finish(results);
    }catch(e){finish({error:String(e&&e.stack||e)})}
  })();
}`);
type EndpointEvent={event:string,alpn:string|false};
type Row={name:string,server:EndpointEvent[],client:EndpointEvent[]};
function run(command:string,args:string[]) {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:30000,
    env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:defaultCA,
      BENCH_SERVER_CERT:defaultCert,BENCH_SERVER_KEY:read(defaultKeyPath)}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(-650));
  return JSON.parse(JSON.parse(line).payload) as Row[];
}
const expected:Record<string,string|false>={
  "overlap-server-pref":"http/1.1",
  "overlap-client-order":"h2",
  "raw-buffer-input":"http/1.1",
  "single-h2":"h2",
  "no-alpn-offer":false,
  "no-alpn-server":false,
  "one-sided-server-only":false,
  "one-sided-client-only":false,
};
function check(rows:Row[]){
  assert.equal(rows.length,Object.keys(expected).length);
  for(const row of rows){
    assert.ok(row.name in expected,row.name);
    const want=expected[row.name]!;
    assert.deepEqual(row.server,[{event:"secureConnection",alpn:want}],row.name+" server");
    assert.deepEqual(row.client,[{event:"secureConnect",alpn:want}],row.name+" client");
  }
  assert.deepEqual(rows.map(r=>r.name),Object.keys(expected));
}
try {
  const ref=run(process.execPath,[probe]);
  check(ref);
  const actual=run(resolve(exe!),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
} finally {rmSync(dir,{recursive:true,force:true})}
