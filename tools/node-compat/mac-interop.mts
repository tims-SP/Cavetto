// Spec: docs/specs/node-compat.md
// Compare the real public entry points without provider-specific test helpers.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-mac-"));
const probe=join(dir,"mac.cjs");
const script=String.raw`{
  const c=process.getBuiltinModule("crypto"),{subtle}=c;
  const report=payload=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
    if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  const hex=bytes=>Buffer.from(bytes).toString('hex');
  const data=Buffer.from(Array.from({length:257},(_,i)=>i%251));
  async function compare(){
    const rows=[];
    for(const name of c.getMacs()){
      const alg=name.replace('-','');
      const key=Buffer.alloc(alg==='siphash'?16:32,10);
      const options=alg==='hmac'?{digest:'sha384'}:
        alg==='gmac'?{cipher:'aes-256-gcm',iv:Buffer.alloc(12,2)}:
        alg==='cmac'?{cipher:'aes-256-cbc'}:
        alg.startsWith('blake')?{customization:Buffer.of(5),salt:Buffer.of(6),outputLength:19}:
        alg.startsWith('kmac')?{customization:Buffer.of(7),outputLength:42}:{};
      const one=c.createMac(name,key,options).update(data).final('hex');
      const m=c.createMac(name,c.createSecretKey(key),options);
      for(let i=0;i<data.length;i+=7)m.update(data.subarray(i,i+7));
      rows.push([name,one,m.final('hex')]);
    }
    const web=[];
    for(const name of ['KMAC128','KMAC256']){
      const key=await subtle.importKey('raw-secret',Buffer.alloc(32,10),name,true,['sign','verify']);
      const jwk=await subtle.exportKey('jwk',key);
      const verify=await subtle.importKey('jwk',jwk,name,false,['verify']);
      const options={name,outputLength:336,customization:Buffer.of(7)};
      const expected=c.createMac(name,Buffer.alloc(32,10),{outputLength:42,customization:Buffer.of(7)}).update(data).final('hex');
      const sig=await subtle.sign(options,key,data);
      web.push([name,jwk.alg,hex(sig),expected,await subtle.verify(options,verify,sig,data),
        await subtle.verify(options,verify,sig,data.subarray(2))]);
    }
    return {rows,web};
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
  assert.equal(ref.rows.length,11);
  for(const [,tag,incremental] of ref.rows)assert.equal(incremental,tag);
  for(const [,mac,tag,expected,valid,invalid] of ref.web){
    assert.ok(mac==="K128"||mac==="K256");
    assert.equal(tag,expected);
    assert.equal(valid,true);
    assert.equal(invalid,false);
  }
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",names:ref.rows.length,web:ref.web.length}));
} finally {rmSync(dir,{recursive:true,force:true})}
