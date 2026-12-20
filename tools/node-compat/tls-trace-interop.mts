// Spec: docs/specs/node-compat.md
// Compare TLS trace opt-in from real loopback handshakes.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-trace-"));
const probe=join(dir,"trace.cjs");
// Single default identity anchored in an explicit test CA.
const defaultCert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const defaultKeyPath=join(keys,"non-trusted-leaf-from-intermediate-key.pem");
const defaultCA=read(join(keys,"ca1-cert.pem"));
const script=String.raw`{
  const tls=process.getBuiltinModule("tls");
  const native=typeof cavettoEmit==="function";
  const defaultCert=${JSON.stringify(defaultCert)};
  const defaultKey=${JSON.stringify(read(defaultKeyPath))};
  const ca=${JSON.stringify(defaultCA)};
  const mode=MODE;
  let received=false,hello=false;
  if(native)process.stderr.write=chunk=>{
    received ||= /Received (TLS )?Record/.test(String(chunk));
    hello ||= /ClientHello/.test(String(chunk));
    return true;
  };
  const result={};
  const fail=where=>e=>{throw new Error(where+": "+(e&&e.code||e&&e.message||e))};
  const finish=()=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  const server=tls.createServer({cert:defaultCert,key:defaultKey,enableTrace:mode==="server"},s=>s.end("done"));
  server.on("error",fail("server"));
  server.listen(0,"127.0.0.1",()=>{
    const s=tls.connect({host:"127.0.0.1",port:server.address().port,ca,servername:"localhost"},()=>{
      if(mode==="late")result.repeated=s.enableTrace()===undefined && s.enableTrace()===undefined;
    });
    s.on("error",fail("client"));
    let data="";
    s.on("data",chunk=>{data+=chunk});
    s.on("end",()=>s.end());
    s.on("close",()=>{
      result.body=data;
      result.closed=s.enableTrace()===null;
      server.close(()=>{
        result.received=received;
        result.hello=hello;
        finish();
      });
    });
  });
}`;
function run(mode:string,command:string,args:string[]) {
  writeFileSync(probe,script.replace("MODE",JSON.stringify(mode)));
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:20000,
    env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:defaultCA,
      BENCH_SERVER_CERT:defaultCert,BENCH_SERVER_KEY:read(defaultKeyPath)}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??"trace subprocess failed: "+r.status);
  const result=JSON.parse(JSON.parse(line).payload) as {body:string;closed:boolean;received:boolean;hello:boolean;repeated?:boolean};
  if(command===process.execPath){
    result.received=mode==="late" ? /NewSessionTicket|Received (TLS )?Record/.test(r.stderr) : /Received (TLS )?Record/.test(r.stderr);
    result.hello=/ClientHello/.test(r.stderr);
  }
  return result;
}
try {
  const modes=["server","late","off"];
  for(const mode of modes) {
    const ref=run(mode,process.execPath,[probe]);
    assert.equal(ref.body,"done");
    assert.equal(ref.closed,true);
    assert.equal(ref.received,mode!=="off");
    assert.equal(ref.hello,mode==="server");
    if(mode==="late")assert.equal(ref.repeated,true);
    const actual=run(mode,resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
    assert.deepEqual(actual,ref,mode);
  }
  console.log(JSON.stringify({status:"PASS",cases:modes.length}));
} finally {rmSync(dir,{recursive:true,force:true})}
