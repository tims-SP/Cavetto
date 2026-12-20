// Spec: docs/specs/node-compat.md
// Compare TLS shared signature schemes across two real protocol versions.
import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import * as tls from "node:tls";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-sigalgs-"));
const probe=join(dir,"sigalgs.cjs");
// The native host and guest share the same installed localhost identity.
const defaultCert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const defaultKeyPath=join(keys,"non-trusted-leaf-from-intermediate-key.pem");
const defaultCA=read(join(keys,"ca1-cert.pem"));
writeFileSync(probe,`{
  const tls=process.getBuiltinModule("tls");
  const cert=${JSON.stringify(defaultCert)};
  const key=${JSON.stringify(read(defaultKeyPath))};
  const cases=[["TLSv1.2","rsa_pss_rsae_sha256:ecdsa_secp256r1_sha256"],["TLSv1.2","ecdsa_secp256r1_sha256:rsa_pss_rsae_sha256"],["TLSv1.3","rsa_pss_rsae_sha256:ecdsa_secp256r1_sha256"],["TLSv1.3","ecdsa_secp256r1_sha256:rsa_pss_rsae_sha256"]];
  const native=typeof cavettoEmit==="function";
  const emit=value=>native?cavettoEmit(JSON.stringify([["text",2,JSON.stringify(value)]])):console.log("result="+JSON.stringify(value));
  let before=[],after=null;
  const fail=q=>{console.error("ERR",q&&q.stack||q);emit({status:"FAIL",payload:String(q&&q.stack||q)});process.exitCode=1};
  try{
    const boot=new tls.TLSSocket();
    before=boot.getSharedSigalgs();
    boot.destroy();
    after=boot.getSharedSigalgs();
  }catch(q){fail(q)}
  const handshakes=[];
  let count=0;
  const server=tls.createServer({cert,key},socket=>{
    socket.on("error",fail);
    const index=count++;
    const original=socket.getSharedSigalgs();
    const other=socket.getSharedSigalgs();
    other.push("mutation");
    const fresh=socket.getSharedSigalgs();
    handshakes[index]=[socket.getProtocol(),original,fresh,original===other];
    socket.resume();
    socket.end();
    if(count===cases.length) server.close(()=>emit({status:"PASS",payload:JSON.stringify({before,after,handshakes})}));
  });
  server.on("error",fail);
  server.listen(0,"127.0.0.1",()=>{
    const port=server.address().port;
    if(native) cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",JSON.stringify({status:"LISTENING",port})],["insert",1,2,null]]));
    else console.log("listening="+port);
  });
}`);
type Case=[version:"TLSv1.2"|"TLSv1.3",sigalgs:string];
type Row=[string,string[],string[],boolean];
type Outcome={before:unknown,after:unknown,handshakes:Row[]};
type ServerResult={status:string,payload:string};
const cases:Case[]=[
  ["TLSv1.2","rsa_pss_rsae_sha256:ecdsa_secp256r1_sha256"],
  ["TLSv1.2","ecdsa_secp256r1_sha256:rsa_pss_rsae_sha256"],
  ["TLSv1.3","rsa_pss_rsae_sha256:ecdsa_secp256r1_sha256"],
  ["TLSv1.3","ecdsa_secp256r1_sha256:rsa_pss_rsae_sha256"],
];
function connect(port:number,[version,sigalgs]:Case){
  return new Promise<string[]>((ok,no)=>{
    const s=tls.connect({host:"127.0.0.1",port,ca:defaultCA,servername:"localhost",minVersion:version,maxVersion:version,sigalgs},()=>{
      try{
        assert.deepEqual(s.getSharedSigalgs(),[]);
        const value=[s.getProtocol()??"",JSON.stringify(s.getSharedSigalgs())];
        s.resume();
        s.end();
        s.once("close",()=>ok(value));
      }catch(e){no(e)}
    });
    s.on("error",no);
  });
}
function launch(command:string,args:string[]){
  return new Promise<{result:ServerResult,clients:string[][]}>((ok,no)=>{
    const child=spawn(command,args,{cwd:dir,env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:defaultCA,BENCH_REPORT_LISTEN:"1",BENCH_SERVER_CERT:defaultCert,BENCH_SERVER_KEY:read(defaultKeyPath)}});
    let out="",err="",started=false,clients:string[][]=[],connected=false;
    const timer=setTimeout(()=>{child.kill("SIGKILL");no(Error("timeout "+out+err))},15000);
    const run=async(port:number)=>{
      try{for(const c of cases)clients.push(await connect(port,c));connected=true}catch(e){child.kill("SIGKILL");clearTimeout(timer);no(e)}
    };
    child.stdout.on("data",(b:Buffer)=>{
      out+=b.toString("utf8");
      const l=out.match(/^listening=(\d+)$/m);
      if(started||!l)return;
      started=true;
      void run(Number(l[1]));
    });
    child.stderr.on("data",(b:Buffer)=>{err+=b.toString("utf8")});
    child.on("error",e=>{clearTimeout(timer);no(e)});
    child.on("close",(code,signal)=>{
      clearTimeout(timer);
      if(code!==0)return no(Error("exit "+code+" "+signal+" "+out+err));
      const r=out.match(/^result=(.*)$/m);
      if(!r||!connected)return no(Error("missing result: "+out));
      ok({result:JSON.parse(r[1]!) as ServerResult,clients});
    });
  });
}
function check(outcome:Outcome,clients:string[][]){
  assert.deepEqual(outcome.before,[]);
  assert.equal(outcome.after,null);
  assert.equal(outcome.handshakes.length,cases.length);
  outcome.handshakes.forEach(([protocol,original,fresh,same],i)=>{
    assert.equal(protocol,cases[i]![0]);
    assert.deepEqual(original,["ECDSA+SHA256","RSA-PSS+SHA256"]);
    assert.deepEqual(fresh,original);
    assert.equal(same,false);
    assert.deepEqual(clients[i],[protocol,"[]"]);
  });
}
try {
  const runs:Outcome[]=[];
  for(const [command,args] of [[process.execPath,[probe]],[resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]]] as [string,string[]][]){
    const {result,clients}=await launch(command,args);
    if(result.status!=="PASS") throw Error(result.payload);
    const outcome=JSON.parse(result.payload) as Outcome;
    check(outcome,clients);
    runs.push(outcome);
  }
  assert.deepEqual(runs[1],runs[0]);
  console.log(JSON.stringify({status:"PASS",cases:cases.length}));
} finally {rmSync(dir,{recursive:true,force:true})}
