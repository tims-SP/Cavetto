// Spec: docs/specs/node-compat.md
// Compare the real public entry points without provider-specific test helpers.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-argon2-"));
const probe=join(dir,"argon2.cjs");
const script=String.raw`{
  const c=process.getBuiltinModule("crypto"),{subtle}=c;
  const report=payload=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
    if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  const attempt=async fn=>{try{return await fn()}catch(e){return [e.name,e.code??null]}};
  const hex=v=>Buffer.from(v).toString("hex");
  async function compare(){
    const rows=[];
    for(const name of ["Argon2d","Argon2i","Argon2id"]){
      const message=Buffer.from("a password 🐼");
      const nonce=new DataView(new Uint8Array([0,1,2,3,4,5,6,7,8,9]).buffer,1,8);
      const secret=Buffer.from("secret");
      const associatedData=Buffer.alloc(48,0xa5);
      const opts={memory:37,parallelism:2,passes:2,nonce,associatedData};
      const p={...opts,secret,message,tagLength:32};
      const params={...opts,name,secretValue:secret,version:19};
      const algorithm=name.toLowerCase();
      const key=await subtle.importKey("raw-secret",message,algorithm,false,["deriveBits","deriveKey"]);
      const sync=hex(c.argon2Sync(algorithm,p));
      const bits=hex(await subtle.deriveBits(params,key,256));
      const aes=await subtle.deriveKey(params,key,{name:"AES-GCM",length:256},true,["encrypt"]);
      const derived=hex(await subtle.exportKey("raw",aes));
      const errors=[];
      for(const override of [{version:16},{memory:1},{parallelism:0},{passes:0},{nonce:new Uint8Array(1)}]){
        errors.push(await attempt(()=>subtle.deriveBits({...params,...override},key,256)));
      }
      for(const length of [null,7,24])errors.push(await attempt(()=>subtle.deriveBits(params,key,length)));
      errors.push(await attempt(()=>subtle.exportKey("raw",key)));
      errors.push(await attempt(()=>subtle.importKey("raw",message,algorithm,false,["deriveBits"])));
      errors.push(await attempt(()=>subtle.importKey("raw-secret",message,algorithm,true,["deriveBits"])));
      errors.push(await attempt(()=>subtle.deriveBits({...params,name:name==="Argon2d"?"Argon2i":"Argon2d"},key,256)));
      let pending=true;
      const job=new Promise((resolve,reject)=>c.argon2(algorithm,p,(err,result)=>{
        if(err||pending)reject(err||Error("synchronous callback"));else resolve(hex(result));
      }));
      message.fill(0);secret.fill(0);associatedData.fill(0);nonce.setUint8(0,0);pending=false;
      rows.push({name:key.algorithm.name,sync,bits,derived,async:await job,errors});
    }
    return rows;
  }
  compare().then(report,e=>report(String(e)));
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
  assert.ok(Array.isArray(ref)&&ref.length===3,JSON.stringify(ref));
  for(const row of ref){
    assert.equal(row.sync,row.bits);
    assert.equal(row.sync,row.async);
    assert.equal(row.sync,row.derived);
    assert.equal(row.errors.length,12);
    for(const error of row.errors)assert.ok(Array.isArray(error));
  }
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",variants:ref.length,errors:36}));
} finally {rmSync(dir,{recursive:true,force:true})}
