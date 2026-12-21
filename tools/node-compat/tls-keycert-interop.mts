// Spec: docs/specs/node-compat.md
// Compare per-connection certificate selection from ALPNCallback on real loopback handshakes.
import {X509Certificate} from "node:crypto";
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-keycert-"));
const probe=join(dir,"keycert.cjs");
// Two independently issued localhost chains, each anchored in an explicit test CA.
const defaultCert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const defaultKeyPath=join(keys,"non-trusted-leaf-from-intermediate-key.pem");
const defaultCA=read(join(keys,"ca1-cert.pem"));
const secondCert=read(join(keys,"leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"intermediate-ca.pem"));
const secondKeyPath=join(keys,"leaf-from-intermediate-key.pem");
const secondCA=read(join(keys,"fake-startcom-root-cert.pem"));
const bothCA=defaultCA+"\n"+secondCA;
writeFileSync(probe,String.raw`{
  const tls=process.getBuiltinModule("tls");
  const native=typeof cavettoEmit==="function";
  const defaultCert=${JSON.stringify(defaultCert)};
  const secondCert=${JSON.stringify(secondCert)};
  const defaultKey=${JSON.stringify(read(defaultKeyPath))};
  const secondKey=${JSON.stringify(read(secondKeyPath))};
  const ca=${JSON.stringify(bothCA)};
  const result={};
  const fail=where=>e=>{throw new Error(where+": "+(e&&e.code||e&&e.message||e))};
  const finish=()=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  const peer=s=>s.getPeerCertificate();
  const dial=(port,protocols)=>new Promise((ok,no)=>{
    const options={host:"127.0.0.1",port,ca,servername:"localhost"};
    if(protocols) options.ALPNProtocols=protocols;
    const s=tls.connect(options,()=>{
      const cert=peer(s);
      const value={raw:Buffer.from(cert.raw).toString("hex"),fingerprint:cert.fingerprint256,alpn:s.alpnProtocol};
      s.resume();
      s.end();
      s.once("close",()=>ok(value));
    });
    s.on("error",no);
  });
  const runCase=current=>new Promise((ok,no)=>{
    const trace=[];
    const identity=current.context?"context":"options";
    const handshakes=new Set();
    let thisMatches=true;
    const server=tls.createServer({cert:defaultCert,key:defaultKey,ALPNCallback:function(info){
      trace.push({id:identity,protocols:Array.from(info.protocols),servername:info.servername,type:typeof this.setKeyCert});
      handshakes.add(this);
      if(this.server!==server) thisMatches=false;
      if(info.protocols.includes("http/1.1"))this.setKeyCert(current.context ? tls.createSecureContext({cert:secondCert,key:secondKey}) : {cert:secondCert,key:secondKey});
      return info.protocols.at(-1);
    }});
    server.on("secureConnection",s=>{
      if(!handshakes.delete(s))thisMatches=false;
      s.end();
    });
    server.on("error",fail("server"));
    server.listen(0,"127.0.0.1",async()=>{
      const port=server.address().port;
      try{
        const first=await dial(port,["h2","http/1.1"]);
        const second=await dial(port,["h2"]);
        const concurrent=await Promise.all([dial(port,["h2","http/1.1"]),dial(port,["h2"])]);
        const exception=[];
        const rejects=value=>function(){
          try{this.setKeyCert(value);exception.push("accepted")}
          catch(e){exception.push([e.name,e.code??null,e.message])}
          return "http/1.1";
        };
        const emptyServer=tls.createServer({cert:defaultCert,key:defaultKey,ALPNCallback:function(){
          trace.push({id:identity,protocols:null,servername:null,type:null});
          if(this.server!==emptyServer) thisMatches=false;
          return rejects({}).call(this);
        }});
        emptyServer.on("secureConnection",s=>s.end());
        emptyServer.on("error",fail("empty"));
        await new Promise((done,err)=>{
          emptyServer.listen(0,"127.0.0.1",()=>dial(emptyServer.address().port,["http/1.1"]).then(()=>emptyServer.close(done),err));
        });
        const secureDefaults=tls.createSecureContext({cert:defaultCert,key:defaultKey});
        const conflict=[];
        for(const operation of [
          ()=>tls.createServer({...secureDefaults,ALPNProtocols:["h2"],ALPNCallback:()=>"h2"}),
          ()=>tls.createServer({ALPNProtocols:["h2"],ALPNCallback:()=>"h2"})
        ]){
          try{const e=operation();e.on("error",()=>{});e.destroy?.();conflict.push("accepted")}
          catch(e){conflict.push([e.name,e.code??null])}
        }
        server.close(()=>ok({first,second,concurrent,trace,thisMatches,emptyError:exception,conflict}));
      }catch(e){no(e)}
    });
  });
  (async()=>{
    for(const current of [{context:false},{context:true}]){
      result[current.context?"context":"options"]=await runCase(current);
    }
    finish();
  })().catch(e=>{
    const line=JSON.stringify({status:"FAIL",payload:JSON.stringify({error:String(e)+" "+String(e.stack)})});
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  });
}`);
function run(command:string,args:string[]) {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:20000,
    env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:bothCA,
      BENCH_SERVER_CERT:defaultCert,BENCH_SERVER_KEY:read(defaultKeyPath),
      BENCH_SNI_CERT:secondCert,BENCH_SNI_KEY:read(secondKeyPath)}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1400));
  return JSON.parse(JSON.parse(line).payload) as Record<"options"|"context",CaseResult>;
}
type Cert={raw:string;fingerprint:string;alpn:string|false};
type Trace={id:string|null;protocols:string[]|null;servername:string|null;type:string|null};
type CaseResult={first:Cert,second:Cert,concurrent:Cert[],trace:Trace[],thisMatches:boolean,emptyError:[string,string|null,string][],conflict:[string,string|null][]};
function checkAll(rows:Record<"options"|"context",CaseResult>){
  if("error" in rows)assert.fail(String(rows.error));
  assert.deepEqual(Object.keys(rows),["options","context"]);
  for(const [name,row] of Object.entries(rows)){
    const id=name;
    const expectedTrace:Trace[]=[
      {id,protocols:["h2","http/1.1"],servername:"localhost",type:"function"},
      {id,protocols:["h2"],servername:"localhost",type:"function"},
      {id,protocols:null,servername:null,type:null}
    ];
    assert.deepEqual(row.concurrent,[row.first,row.second],name+" concurrent identities stay isolated");
    assert.deepEqual(row.trace.slice(0,2),expectedTrace.slice(0,2),name+" callback input");
    const sorted=(trace:Trace[])=>trace.slice().sort((a,b)=>(a.protocols?.length??0)-(b.protocols?.length??0));
    assert.deepEqual(sorted(row.trace.slice(2)),sorted(expectedTrace),name+" concurrent callback input");
    row.trace=sorted(row.trace);
    assert.equal(row.thisMatches,true,name+" callback this is same server socket");
    assert.equal(row.first.alpn,"http/1.1",name+" callback protocol selected");
    assert.equal(row.second.alpn,"h2",name+" callback protocol selected again");
    assert.equal(row.first.raw,new X509Certificate(secondCert).raw.toString("hex"),name+" selected identity");
    assert.equal(row.second.raw,new X509Certificate(defaultCert).raw.toString("hex"),name+" default restored");
    assert.notEqual(row.first.fingerprint,row.second.fingerprint);
    assert.match(row.first.fingerprint,/^[0-9A-F]{2}(:[0-9A-F]{2}){31}$/,name+" fingerprint shape");
    assert.deepEqual(row.emptyError,[["Error",null,"SetKeyCert"]],name+" empty setKeyCert");
    assert.deepEqual(row.conflict.map(x=>x[1]),["ERR_TLS_ALPN_CALLBACK_WITH_PROTOCOLS","ERR_TLS_ALPN_CALLBACK_WITH_PROTOCOLS"],name+" ALPN conflict");
    assert.deepEqual(row.conflict.map(x=>x[0]),["TypeError","TypeError"],name+" ALPN conflict type");
  }
  assert.deepEqual(rows.options.first,rows.context.first,"options and SecureContext same first identity");
  assert.deepEqual(rows.options.second,rows.context.second,"options and SecureContext same default next connection");
}
try {
  const ref=run(process.execPath,[probe]);
  checkAll(ref);
  const actual=run(resolve(exe!),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  checkAll(actual);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(ref).length}));
} finally {rmSync(dir,{recursive:true,force:true})}
