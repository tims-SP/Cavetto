// Spec: docs/specs/node-compat.md
// Require a new HTTPS connection for each check. Never reuse a session.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if (!exe || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const fixtures=resolve(import.meta.dirname,"../../crates/cavetto-spidermonkey/tests/fixtures/node-tls");
const fixture=(file:string)=>readFileSync(join(fixtures,file),"utf8");
const ca=fixture("ca.pem"), cert=fixture("server.pem"), key=fixture("server-key.pem");
const dir=mkdtempSync(join(tmpdir(),"cavetto-ca-"));
const probe=join(dir,"ca.cjs");
const script=String.raw`{
  const tls=process.getBuiltinModule("tls"), https=process.getBuiltinModule("https");
  const ca=${JSON.stringify(ca)};
  const native=typeof cavettoEmit==="function";
  const identity=native ? {} : {
    cert:process.getBuiltinModule("fs").readFileSync(${JSON.stringify(join(fixtures,"server.pem"))}),
    key:process.getBuiltinModule("fs").readFileSync(${JSON.stringify(join(fixtures,"server-key.pem"))}),
  };
  let accepted=0;
  const server=https.createServer(identity,(_req,res)=>{accepted++;res.end("verified")});
  const dial=options=>new Promise(resolve=>{
    const req=https.request({host:"127.0.0.1",port:server.address().port,agent:false,...options},res=>{
      let data="";
      res.on("data",chunk=>data+=chunk);
      res.on("end",()=>resolve(data));
    });
    req.on("error",()=>resolve("rejected"));
    req.end();
  });
  server.listen(0,"127.0.0.1",async()=>{
    const result=[];
    const initial=tls.getCACertificates();
    tls.setDefaultCACertificates([]);
    result.push(await dial({}),await dial({ca}));
    tls.setDefaultCACertificates([tls.rootCertificates[0]]);
    result.push(await dial({}));
    const bytes=Buffer.from("xxx"+ca+"yyy");
    tls.setDefaultCACertificates([new DataView(bytes.buffer,bytes.byteOffset+3,bytes.length-6),ca]);
    bytes.fill(0);
    const good=tls.getCACertificates();
    result.push(good.length,initial!==good,Object.isFrozen(good),await dial({}));
    try {tls.setDefaultCACertificates(["invalid"])} catch(e) {result.push(e.code)}
    result.push(tls.getCACertificates()===good,await dial({}),await dial({servername:"mismatch.invalid"}));
    tls.setDefaultCACertificates([]);
    result.push(await dial({}),accepted);
    server.close(()=>{
      const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
      if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
      else console.log("result="+line);
    });
  });
}`;
function run(command:string,args:string[]) {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:12000,
    env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:ca,BENCH_SERVER_CERT:cert,BENCH_SERVER_KEY:key}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(-650));
  return JSON.parse(JSON.parse(line).payload);
}
try {
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe]);
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(ref,["rejected","verified","rejected",1,true,true,"verified","ERR_CRYPTO_OPERATION_FAILED",true,"verified","rejected","rejected",3]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",results:actual}));
} finally {rmSync(dir,{recursive:true,force:true})}
