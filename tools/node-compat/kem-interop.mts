// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {createHash,decapsulate,encapsulate,generateKeyPairSync} from "node:crypto";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0")throw Error("Expected node_async and Node.js 24.24.0");
const algorithms=["prime256v1","secp384r1","secp521r1","x25519","ml-kem-512","ml-kem-768","ml-kem-1024"];
function digest(bytes:Uint8Array){return createHash("sha256").update(bytes).digest("hex")}
const cases=algorithms.map(name=>{
  const {publicKey,privateKey}=name==="x25519"?generateKeyPairSync("x25519"):
    name.startsWith("ml-kem-")?generateKeyPairSync(name as "ml-kem-512"|"ml-kem-768"|"ml-kem-1024"):
    generateKeyPairSync("ec",{namedCurve:name});
  const {sharedKey,ciphertext}=encapsulate(publicKey);
  return {name,privateKey,expected:digest(sharedKey),size:sharedKey.length,ciphertext};
});
// The fixture contains fresh, disposable private keys. Restrict it to this
// user, remove it in finally, and never include its source in diagnostics.
const inputs=cases.map(({name,privateKey,ciphertext})=>({
  name,pem:privateKey.export({format:"pem",type:"pkcs8"}),input:ciphertext.toString("base64"),
}));
const script=String.raw`(async()=>{
  const c=process.getBuiltinModule("crypto");
  function check(v,description){if(!v)throw Error(description)}
  function digest(v){return c.createHash("sha256").update(v).digest("hex")}
  function call(fn,...args){
    let sync=true,calls=0;
    const promise=new Promise((resolve,reject)=>{
      check(fn(...args,(err,result)=>{
        check(!sync&&++calls===1,"callback ordering");
        if(err)reject(err);else resolve(result);
      })===undefined,"callback return");
    });
    sync=false;
    return promise;
  }
  function errorCode(fn){try{fn()}catch(e){return e.code}}
  const results=[];
  check(c.encapsulate.length===2&&c.decapsulate.length===3,"function length");
  for(const {name,pem,input} of `+JSON.stringify(inputs)+String.raw`){
    const priv=c.createPrivateKey(pem),pub=c.createPublicKey(priv);
    const bytes=Buffer.concat([Buffer.of(17),Buffer.from(input,"base64"),Buffer.of(22)]);
    const slice=new DataView(bytes.buffer,bytes.byteOffset+1,bytes.length-2);
    const sync=c.decapsulate(priv,slice);
    const pending=call(c.decapsulate,priv,slice);
    bytes.fill(0);
    const asyncResult=await pending;
    check(Buffer.isBuffer(sync)&&Buffer.isBuffer(asyncResult)&&sync.equals(asyncResult),"snapshot "+name);
    const entries=[];
    for(const result of [c.encapsulate(pub),await call(c.encapsulate,priv)]){
      const {ciphertext,sharedKey}=result;
      check(Buffer.isBuffer(sharedKey)&&Buffer.isBuffer(ciphertext),"result type");
      check(sharedKey.buffer!==ciphertext.buffer,"separate backing stores");
      check(c.decapsulate({key:pem},ciphertext).equals(sharedKey),"private import");
      entries.push([ciphertext.toString("base64"),digest(sharedKey),sharedKey.length]);
    }
    check(errorCode(()=>c.encapsulate(pub,1))==="ERR_INVALID_ARG_TYPE","callback type");
    check(errorCode(()=>c.decapsulate(priv,1))==="ERR_INVALID_ARG_TYPE","input type");
    check(errorCode(()=>c.decapsulate(pub,slice))==="ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE","role");
    check(errorCode(()=>c.decapsulate(priv,Buffer.of(1)))==="ERR_CRYPTO_OPERATION_FAILED","invalid input");
    let rejected=false;
    try{await call(c.decapsulate,priv,Buffer.of(1))}catch(e){rejected=e.message==="Deriving bits failed"}
    check(rejected,"error callback "+name);
    results.push({name,entries,digest:digest(sync)});
  }
  const line=JSON.stringify({status:"PASS",payload:JSON.stringify(results)});
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
})().catch(e=>cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",JSON.stringify({status:"FAIL",reason:e.message})],["insert",1,2,null]])))`;
const dir=mkdtempSync(join(tmpdir(),"cavetto-kem-"));
try{
  const probe=join(dir,"kem.cjs");
  writeFileSync(probe,script,{mode:0o600});
  const r=spawnSync(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],
    {cwd:dir,encoding:"utf8",timeout:18000,env:{...process.env,BENCH_DENY:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??"KEM runner failed");
  const result=JSON.parse(line);
  assert.equal(result.status,"PASS",result.reason);
  const rows=JSON.parse(result.payload);
  assert.equal(rows.length,cases.length);
  cases.forEach(({name,privateKey,size,expected},i)=>{
    const row=rows[i];
    assert.equal(row.name,name);
    assert.ok(row.digest===expected,name);
    assert.equal(row.entries.length,2);
    for(const [raw,hash,n] of row.entries){
      assert.equal(n,size);
      assert.ok(digest(decapsulate(privateKey,Buffer.from(raw,"base64")))===hash,name);
    }
  });
  console.log(JSON.stringify({status:"PASS",algorithms:rows.length,encapsulations:2*rows.length,decapsulations:2*rows.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
