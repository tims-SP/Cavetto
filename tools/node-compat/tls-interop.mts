// Spec: docs/specs/node-compat.md
// Exercise the public helper separately from certificate chain verification.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-tls-"));
const probe=join(dir,"identities.cjs");
const script=String.raw`{
  const tls=process.getBuiltinModule("tls");
  const constants=process.getBuiltinModule("constants");
  const crypto=process.getBuiltinModule("crypto");
  const hosts=["bücher.de","xn--bcher-kva.de","bad x","127.1","127.0.0.1","[::1]","::1","::ffff:127.0.0.1",
    "::1%lo","host..","FOO.COM.","localhost","www.test.com",".test.com","com","a.b.c","bar.a.com",
    "xxx.a.com","x.test.com","a%","bad|host","a\n","127.0.0.1.."];
  const alternatives=["DNS:xn--bcher-kva.de","IP Address:127.0.0.1","IP Address:::1",
    "IP Address:bad, IP Address:0:0:0:0:0:0:0:1","DNS:*.com","DNS:*.test.com","DNS:*.a.com","DNS:xx*xx.a.com",
    "DNS:foo.com",'DNS:"local"host','DNS:"no, DNS:localhost"','DNS:"a\\u002eb.c"','DNS:"a','DNS:"\\x22"',
    "DNS:bad..x","DNS:foo.com,DNS:localhost","URI:http://localhost/",""];
  const results=[];
  for(const host of hosts) for(const subjectaltname of alternatives) {
    const cert={subject:{CN:["localhost","bar.a.com"]},subjectaltname};
    try {
      const e=tls.checkServerIdentity(host,cert);
      results.push(e ? [e.code,e.reason,e.host,e.cert===cert,e instanceof Error,String(e)] : null);
    } catch(e) {results.push([e.code,e.name,e.message,String(e)]);}
  }
  const contexts=[tls.SecureContext(),new tls.SecureContext(),tls.createSecureContext()];
  const ciphers=tls.getCiphers();
  const payload=JSON.stringify({
    results,ciphers,compression:tls.getCertificateCompressionAlgorithms(),
    contexts:contexts.map(c=>[c instanceof tls.SecureContext,Object.keys(c),typeof c.context]),
    defaults:[tls.DEFAULT_MIN_VERSION,tls.DEFAULT_MAX_VERSION,tls.DEFAULT_ECDH_CURVE,
      tls.CLIENT_RENEG_LIMIT,tls.CLIENT_RENEG_WINDOW,constants.defaultCoreCipherList===tls.DEFAULT_CIPHERS,
      constants.defaultCipherList===tls.DEFAULT_CIPHERS,crypto.constants.defaultCoreCipherList===tls.DEFAULT_CIPHERS],
    consistent:tls.DEFAULT_CIPHERS.split(":").every(name=>ciphers.includes(name.toLowerCase())),
  });
  const text=JSON.stringify({status:"PASS",payload});
  if(typeof cavettoEmit==="function") cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
  else console.log("result="+text);
}`;
type Report={results:unknown[];contexts:unknown[];defaults:unknown[];ciphers:string[];compression:string[];consistent:boolean};
function run(command:string,args:string[]):Report {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:10000,env:{...process.env,BENCH_DENY:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1000));
  return JSON.parse(JSON.parse(line).payload);
}
try {
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe]);
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.equal(actual.results.length,414);
  for(let i=0;i<ref.results.length;i++) assert.deepEqual(actual.results[i],ref.results[i],"case "+i);
  assert.deepEqual(actual.contexts,ref.contexts);
  assert.deepEqual(actual.defaults,ref.defaults);
  assert.ok(actual.consistent && actual.ciphers.length>0);
  assert.deepEqual(actual.ciphers,[...new Set(actual.ciphers)].sort());
  for(const name of actual.ciphers) assert.ok(ref.ciphers.includes(name),name);
  for(const name of actual.compression) assert.ok(ref.compression.includes(name),name);
  console.log(JSON.stringify({status:"PASS",cases:actual.results.length,ciphers:actual.ciphers,compression:actual.compression}));
} finally {rmSync(dir,{recursive:true,force:true});}
