// Spec: docs/specs/node-compat.md
// Compare TLS session-resumption interop (getSession/setSession/
// isSessionReused/session event) from real loopback TLS 1.2 and TLS 1.3 handshakes.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-session-"));
const probe=join(dir,"session.cjs");
// Single default identity anchored in an explicit test CA.
const defaultCert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const defaultKeyPath=join(keys,"non-trusted-leaf-from-intermediate-key.pem");
const defaultKey=read(defaultKeyPath);
const defaultCA=read(join(keys,"ca1-cert.pem"));
try{
for(const version of ["TLSv1.2","TLSv1.3"]){
const script=String.raw`{
  const tls=process.getBuiltinModule("tls");
  const native=typeof cavettoEmit==="function";
  const cert=${JSON.stringify(defaultCert)};
  const key=${JSON.stringify(defaultKey)};
  const ca=${JSON.stringify(defaultCA)};
  const result={};
  const fail=where=>e=>{throw new Error(where+": "+(e&&e.code||e&&e.message||e))};
  const finish=()=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  const version=${JSON.stringify(version)};
  const options={minVersion:version,maxVersion:version};
  const server=tls.createServer({...options,key,cert},s=>{
    s.on("error",fail("server transport"));
    s.resume();
    s.end("body");
  });
  const rows=[];
  const dial=(index,session)=>{
    const row={order:[]};
    rows.push(row);
    const s=tls.connect({...options,ca,host:"127.0.0.1",servername:"localhost",
      port:server.address().port,session});
    let initial,offer;
    s.on("error",fail("client"));
    s.on("secureConnect",()=>{
      row.order.push("secure");
      initial=s.getSession();
      row.protocol=s.getProtocol();
      row.reused=s.isSessionReused();
      row.initial=Buffer.isBuffer(initial)&&initial.length>0;
      row.copies=initial!==s.getSession()&&initial.equals(s.getSession());
    });
    s.on("session",value=>{
      row.order.push("session");
      if(!offer){
        offer=Buffer.from(value);
        row.newSession=!initial.equals(value);
        row.matches=s.getSession().equals(value);
        value[0]^=1;
        row.independent=!value.equals(s.getSession());
      }
    });
    s.on("end",()=>row.order.push("end"));
    s.on("close",()=>{
      row.closed=s.getSession()===null;
      if(index===0){
        if(!offer)throw Error("missing first session");
        dial(1,offer);
      }else if(index===1){
        dial(2,Buffer.alloc(32));
      }else server.close(()=>{result.rows=rows;finish()});
    });
    s.resume();
  };
  server.on("error",fail("server"));
  server.listen(0,"127.0.0.1",()=>dial(0));
}`;
function run(command:string,args:string[]) {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:20000,
    env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:defaultCA,
      BENCH_SERVER_CERT:defaultCert,BENCH_SERVER_KEY:defaultKey}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  const err=r.stderr??"";
  if(err.includes(defaultKey)||err.includes("BEGIN PRIVATE KEY")||err.includes("BEGIN RSA PRIVATE KEY"))
    assert.fail("raw secret in stderr");
  if(/\b[A-Za-z0-9+/]{40,}={0,2}\b/.test(err))
    assert.fail("possible raw session or secret bytes in stderr");
  assert.ok(r.status===0 && line,"session subprocess failed: "+r.status);
  return JSON.parse(JSON.parse(line).payload) as {rows:Array<{
    order:string[],initial:boolean,copies:boolean,reused:boolean,protocol:string,
    matches?:boolean,independent?:boolean,newSession?:boolean,closed:boolean
  }>};
}
writeFileSync(probe,script);
const ref=run(process.execPath,[probe]);
assert.deepEqual(ref.rows.map(row=>row.reused),[false,true,false]);
assert.equal(ref.rows[0]?.newSession,version==="TLSv1.3");
assert.equal(ref.rows[0]?.matches,true);
assert.equal(ref.rows[0]?.independent,true);
for(const row of ref.rows){
  assert.equal(row.order[0],"secure");
  assert.equal(row.order.at(-1),"end");
  assert.ok(row.initial&&row.copies&&row.closed);
  assert.equal(row.protocol,version);
}
const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
assert.deepEqual(actual,ref);
}
console.log(JSON.stringify({status:"PASS",cases:6}));
}finally{rmSync(dir,{recursive:true,force:true})}
