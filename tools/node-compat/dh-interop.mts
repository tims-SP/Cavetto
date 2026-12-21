// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {createHash,getDiffieHellman} from "node:crypto";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0")throw Error("Expected node_async and Node.js 24.24.0");
const names=["modp14","modp15","modp16","modp17","modp18"];
const peers=names.map(name=>getDiffieHellman(name));
const inputs=peers.map((peer,i)=>[names[i],peer.generateKeys("hex")]);
// Exchange public values only. Keep private keys and raw shared secrets local.
const script=String.raw`{
  const c=process.getBuiltinModule("crypto");
  const payload=`+JSON.stringify(inputs)+String.raw`.map(([name,hex])=>{
    const group=c.DiffieHellmanGroup(name.toUpperCase());
    const prime=group.getPrime();
    for(const key of [Buffer.of(1),prime]){
      let rejected=false;
      try{group.computeSecret(key)}
      catch(e){rejected=e instanceof RangeError&&e.code==="ERR_CRYPTO_INVALID_KEYLEN"}
      if(!rejected)throw Error("DH peer key validation");
    }
    const bytes=Buffer.concat([Buffer.of(0),prime,Buffer.of(0)]);
    const view=new DataView(bytes.buffer,bytes.byteOffset+1,prime.length);
    const local=c.createDiffieHellman(view,"02","hex");
    bytes.fill(0);
    const pub=local.generateKeys("base64");
    const secret=local.computeSecret(hex,"hex");
    const clone=c.DiffieHellman(prime.toString("hex"),"hex");
    const imported=clone.setPrivateKey(local.getPrivateKey("hex"),"hex");
    const encoded=clone.computeSecret(Buffer.from(hex,"hex"),"buffer","base64");
    const desc=Object.getOwnPropertyDescriptor(group,"verifyError");
    return {pub,digest:c.createHash("sha256").update(secret).digest("hex"),size:secret.length,
      ok:imported===clone&&clone.generateKeys("base64")===pub&&encoded===secret.toString("base64")&&
        desc.enumerable&&!desc.writable&&!desc.configurable&&desc.value===0&&
        group.constructor===c.DiffieHellmanGroup&&local.constructor===c.DiffieHellman&&
        c.createDiffieHellmanGroup===c.getDiffieHellman&&group.computeSecret===clone.computeSecret};
  });
  const line=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
}`;
const dir=mkdtempSync(join(tmpdir(),"cavetto-dh-"));
try{
  const probe=join(dir,"dh.cjs");
  writeFileSync(probe,script);
  const r=spawnSync(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],
    {cwd:dir,encoding:"utf8",timeout:12000,env:{...process.env,BENCH_DENY:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(-640));
  const rows=JSON.parse(JSON.parse(line).payload);
  assert.equal(rows.length,peers.length);
  peers.forEach((peer,i)=>{
    const row=rows[i];
    assert.ok(row.ok,names[i]);
    assert.equal(row.size,peer.getPrime().length);
    const secret=peer.computeSecret(row.pub,"base64");
    assert.equal(row.digest,createHash("sha256").update(secret).digest("hex"));
  });
  console.log(JSON.stringify({status:"PASS",groups:names.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
