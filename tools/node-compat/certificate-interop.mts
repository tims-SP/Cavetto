// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {generateKeyPairSync,sign} from "node:crypto";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-spkac-"));
const probe=join(dir,"certificate.cjs");

function tlv(tag:number,...fields:Buffer[]){
  const body=Buffer.concat(fields),n=body.length;
  assert(n<65536);
  const length=n<128?[n]:n<256?[129,n]:[130,n>>>8,n&255];
  return Buffer.concat([Buffer.from([tag,...length]),body]);
}

const fixtures=[
  {keys:generateKeyPairSync("rsa",{modulusLength:2048}),digest:"sha256",alg:"300d06092a864886f70d01010b0500"},
  {keys:generateKeyPairSync("ec",{namedCurve:"prime256v1"}),digest:"sha256",alg:"300a06082a8648ce3d040302"},
  {keys:generateKeyPairSync("ec",{namedCurve:"secp384r1"}),digest:"sha384",alg:"300a06082a8648ce3d040303"},
  {keys:generateKeyPairSync("ed25519"),digest:null,alg:"300506032b6570"},
].map(({keys,digest,alg})=>{
  const key=keys.publicKey.export({format:"der",type:"spki"});
  const challenge=Buffer.from("test challenge");
  const signed=tlv(48,key,tlv(22,challenge));
  const signature=sign(digest,signed,keys.privateKey);
  const der=tlv(48,signed,Buffer.from(alg,"hex"),tlv(3,Buffer.of(0),signature));
  const corrupt=(i:number)=>{
    const changed=Buffer.from(der);
    changed[i]=changed.readUInt8(i)^1;
    return changed.toString("base64");
  };
  return [der.toString("base64"),corrupt(der.length-1),corrupt(der.indexOf(challenge))];
});
const script=String.raw`{
  const {Certificate:C,secureHeapUsed}=process.getBuiltinModule("crypto");
  const first=secureHeapUsed();
  first.used=7;
  const heap=secureHeapUsed();
  const rows=`+JSON.stringify(fixtures)+String.raw`.map(([text,bad,changed])=>{
    const a=Buffer.from("!"+text+"!");
    const view=new DataView(a.buffer,a.byteOffset+1,a.length-2);
    const {verifySpkac,exportChallenge,exportPublicKey}=C();
    return [verifySpkac(view),C.verifySpkac(Buffer.from(text).toString("hex"),"hex"),
      verifySpkac(bad),verifySpkac(changed),exportChallenge(bad).toString(),
      exportPublicKey(view).toString(),exportPublicKey("!"),exportChallenge("!")];
  });
  const payload=[heap,Number.isNaN(heap.utilization),rows,C.verifySpkac===C.prototype.verifySpkac];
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
  for(const row of ref[2])assert.deepEqual(row.slice(0,5),[true,true,false,false,"test challenge"]);
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",algorithms:fixtures.length,tampered:fixtures.length*2}));
} finally {rmSync(dir,{recursive:true,force:true})}
