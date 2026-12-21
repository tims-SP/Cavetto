// Spec: docs/specs/node-compat.md
// Compare the public Node.js PFX fixtures without writing raw key material to logs.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2],checkout=process.argv[3];
if(!exe||!checkout||process.versions.node!=="24.24.0")throw Error("Expected node_async, Node test checkout and Node.js 24.24.0");
const fixtures=[
  ["rsa_cert","sample"],["agent1","sample"],["agent6","sample"],["agent10","sample"],
  ["ec",""],["ec10","sample"],["cert-without-key","test"],["legacy","legacy"],
  ["agent1-fips","password"],["ec-fips","password"],["cert-without-key-fips","password"],
] as const;
const data=fixtures.map(([name,password])=>[name,password,
  readFileSync(join(checkout,"test/fixtures/keys",name+".pfx"),"base64")]);
const script=String.raw`{
  const c=process.getBuiltinModule("crypto");
  const digest=data=>c.createHash("sha256").update(data).digest("hex");
  function inspect(bundle,options){
    try {
      const {privateKey:key,certificate:cert,additionalCertificates:others}=c.parsePKCS12(bundle,options);
      return [key?.asymmetricKeyType??null,key&&digest(key.export({type:"pkcs8",format:"der"})),
        cert&&digest(cert.raw),cert&&cert.checkPrivateKey(key),others.map(x=>digest(x.raw))];
    } catch(error) {
      return [error.name,error.code];
    }
  }
  const results=${JSON.stringify(data)}.map(([name,text,data])=>{
    const raw=Buffer.from(data,"base64");
    const bundle=Buffer.concat([Buffer.of(11),raw,Buffer.of(22)]);
    const view=new DataView(bundle.buffer,bundle.byteOffset+1,raw.length);
    const password=Buffer.from("X"+text+"Y");
    const passphrase=new DataView(password.buffer,password.byteOffset+1,password.length-2);
    const valid=inspect(view,{passphrase});
    if(password.toString()!=="X"+text+"Y")throw Error("Mutated password view");
    const wrong=inspect(raw,{passphrase:"wrongpassphrase"});
    raw[Math.floor(raw.length/2)]^=1;
    return {name,valid,wrong,tampered:inspect(raw,{passphrase:text})};
  });
  const empty=new Uint8Array();
  const errors=[inspect(null),inspect("string"),inspect(empty),inspect(empty,null),inspect(empty,[]),
    inspect(empty,{passphrase:null}),inspect(empty,{passphrase:"a\0b"}),inspect(empty,{passphrase:Buffer.of(0)})];
  const line=JSON.stringify({status:"PASS",results,errors});
  if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
  else console.log("result="+line);
}`;
type Result={results:{name:string;valid:unknown[];wrong:string[];tampered:string[]}[];errors:string[][]};
function run(command:string,args:string[]):Result {
  const r=spawnSync(command,args,{encoding:"utf8",timeout:25000,env:{...process.env,BENCH_DENY:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(-480));
  return JSON.parse(line);
}
const dir=mkdtempSync(join(tmpdir(),"cavetto-pfx-"));
try {
  const probe=join(dir,"probe.cjs");
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe]);
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  for(const [i,row] of ref.results.entries()){
    if(row.name==="legacy")assert.equal(row.valid[1],"ERR_CRYPTO_UNSUPPORTED_OPERATION");
    else if(row.name.startsWith("cert-without-key"))assert.deepEqual(row.valid.slice(0,4),[null,null,null,null]);
    else assert.equal(row.valid[3],true);
    assert.equal(row.wrong[1],"ERR_OSSL_PKCS12_MAC_VERIFY_FAILURE");
    assert.equal(row.tampered[1],"ERR_OSSL_PKCS12_MAC_VERIFY_FAILURE");
    assert.deepEqual(actual.results[i],row);
  }
  assert.deepEqual(actual.errors,ref.errors);
  console.log(JSON.stringify({status:"PASS",bundles:ref.results.length,tampered:ref.results.length,
    wrongPasswords:ref.results.length,invalidArguments:ref.errors.length}));
} finally {rmSync(dir,{recursive:true,force:true});}
