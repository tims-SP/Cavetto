// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {createECDH} from "node:crypto";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-ecdh-"));
const probe=join(dir,"ecdh.cjs");

const fixtures=["secp256k1","prime256v1","secp384r1","secp521r1","brainpoolP256r1"].map(name=>{
  const a=createECDH(name),b=createECDH(name);
  a.generateKeys();b.generateKeys();
  return [name,a.getPrivateKey("hex"),b.getPublicKey("hex","compressed")];
});
const script=String.raw`{
  const {ECDH:C,createECDH}=process.getBuiltinModule("crypto");
  function error(fn){try{fn();return null}catch(e){return [e.name,e.code]}}
  const payload=`+JSON.stringify(fixtures)+String.raw`.map(([name,priv,peer])=>{
    const a=C(name),b=new C(name),p=createECDH(name);
    const errors=[error(()=>a.getPublicKey()),error(()=>a.getPrivateKey()),error(()=>a.setPrivateKey(Buffer.of(0)))];
    const pub=b.generateKeys("buffer","compressed");
    const copy=Buffer.from(priv,"hex");
    a.setPrivateKey(copy);
    copy.fill(0);
    const before=a.getPublicKey("hex");
    const forms=["compressed","uncompressed","hybrid"].map(format=>{
      const key=a.getPublicKey("hex",format);
      const converted=C.convertKey(key,name,"hex","hex","compressed");
      const data=C.convertKey(peer,name,"hex","buffer",format);
      return [key,converted,a.computeSecret(data,"buffer","hex")];
    });
    const hybrid=Buffer.from(forms[2][0],"hex");
    hybrid[0]^=1;
    errors.push(error(()=>a.setPublicKey(hybrid)),error(()=>a.computeSecret(hybrid)),error(()=>C.convertKey(hybrid,name)));
    const agreed=Buffer.compare(a.computeSecret(pub),b.computeSecret(a.getPublicKey()))===0;
    const unchanged=before===a.getPublicKey("hex");
    a.setPublicKey(pub);
    errors.push(error(()=>a.computeSecret(pub)));
    p.setPrivateKey(Buffer.of(2));
    return {name,forms,agreed,unchanged,errors,short:p.getPrivateKey("hex"),
      valid:p instanceof C&&b instanceof C&&a.constructor===C};
  });
  const line=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
  if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
  else console.log("result="+line);
}`;
function run(command:string,args:string[]) {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:12000,env:{...process.env,BENCH_DENY:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(-640));
  return JSON.parse(JSON.parse(line).payload);
}
try {
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe]);
  for(const row of ref){
    assert.equal(row.agreed&&row.unchanged&&row.valid,true);
    assert.equal(row.short,"02");
    assert.equal(new Set(row.forms.map((e:string[])=>e[2])).size,1);
  }
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",curves:fixtures.length,formats:fixtures.length*3}));
} finally {rmSync(dir,{recursive:true,force:true})}
