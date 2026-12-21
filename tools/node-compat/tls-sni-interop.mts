// Spec: docs/specs/node-compat.md
// Compare SNI context selection on real loopback handshakes.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-sni-"));
const probe=join(dir,"sni.cjs");
// Two independently issued localhost chains, each anchored in an explicit test CA.
const defaultCert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const defaultKeyPath=join(keys,"non-trusted-leaf-from-intermediate-key.pem");
const defaultCA=read(join(keys,"ca1-cert.pem"));
const secondCert=read(join(keys,"leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"intermediate-ca.pem"));
const secondKeyPath=join(keys,"leaf-from-intermediate-key.pem");
const secondCA=read(join(keys,"fake-startcom-root-cert.pem"));
const bothCA=defaultCA+"\n"+secondCA;
writeFileSync(probe,String.raw`{
  const tls=process.getBuiltinModule("tls");
  const native=typeof cavettoEmit==="function";
  const defaultCert=${JSON.stringify(defaultCert)};
  const secondCert=${JSON.stringify(secondCert)};
  const defaultKey=${JSON.stringify(read(defaultKeyPath))};
  const secondKey=${JSON.stringify(read(secondKeyPath))};
  const ca=${JSON.stringify(bothCA)};
  const result={serverLeaves:[]};
  const fail=where=>e=>{throw new Error(where+": "+(e&&e.code||e&&e.message||e))};
  const finish=()=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  const fp=s=>s.getPeerCertificate().fingerprint256;
  // Every client dials servername "localhost" so hostname verification passes
  // against both installed identities.
  const dial=port=>new Promise((ok,no)=>{
    const s=tls.connect({host:"127.0.0.1",port,ca,servername:"localhost"},()=>{
      const value=fp(s);
      s.resume();
      s.end();
      s.once("close",()=>ok(value));
    });
    s.on("error",no);
  });
  const server=tls.createServer({cert:defaultCert,key:defaultKey});
  // A valid certificate paired with another identity's key is not installed.
  if(native) {
    for(const operation of [
      ()=>server.addContext("localhost",{cert:defaultCert,key:secondKey}),
      ()=>server.setSecureContext({cert:secondCert,key:defaultKey})
    ]){
      let denied=false;
      try {operation()} catch(error) {denied=error.code==="EACCES"}
      if(!denied) throw Error("uninstalled TLS identity was accepted");
    }
  }
  server.on("error",fail("server"));
  // Hold the connection open until the client ends; never end it unconditionally.
  server.on("secureConnection",socket=>{
    result.serverLeaves.push(socket.getX509Certificate().fingerprint256);
    socket.on("end",()=>socket.end());
    socket.resume();
  });
  server.listen(0,"127.0.0.1",async()=>{
    const port=server.address().port;
    try{
      // 1. Initial default identity.
      result.initial=await dial(port);
      // 2. Hold a connection open, then change the default context.
      const held=new Promise((ok,no)=>{
        const s=tls.connect({host:"127.0.0.1",port,ca,servername:"localhost"},()=>{
          const before=fp(s);
          server.setSecureContext({cert:secondCert,key:secondKey});
          const after=fp(s);
          s.resume();
          s.end();
          s.once("close",()=>ok([before,after]));
        });
        s.on("error",no);
      });
      result.held=await held;
      // 3. Future connections see the new default.
      result.afterSet=await dial(port);
      // 4. addContext("localhost", default) overrides the default context.
      server.addContext("localhost",{cert:defaultCert,key:defaultKey});
      result.added=await dial(port);
      // 5. Replace the name with the second identity via createSecureContext.
      server.addContext("localhost",tls.createSecureContext({cert:secondCert,key:secondKey}));
      result.replaced=await dial(port);
      // 6. Empty servername is rejected by addContext.
      try{server.addContext("",{cert:defaultCert,key:defaultKey});result.emptyName="accepted"}
      catch(e){result.emptyName=[e.name,e.code??null]}
      server.close(()=>{
        const next=tls.createServer({cert:defaultCert,key:defaultKey},s=>s.resume());
        next.on("error",fail("next"));
        next.addContext("localhost",{cert:secondCert,key:secondKey});
        next.listen(0,"127.0.0.1",async()=>{
          result.prelisten=await dial(next.address().port);
          next.close(finish);
        });
      });
    }catch(e){server.close(()=>{throw e})}
  });
}`);
function run(command:string,args:string[]) {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:12000,
    env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:bothCA,
      BENCH_SERVER_CERT:defaultCert,BENCH_SERVER_KEY:read(defaultKeyPath),
      BENCH_SNI_CERT:secondCert,BENCH_SNI_KEY:read(secondKeyPath)}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(-650));
  return JSON.parse(JSON.parse(line).payload);
}
try {
  const ref=run(process.execPath,[probe]);
  const actual=run(resolve(exe!),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(ref.serverLeaves,[ref.initial,ref.initial,ref.afterSet,ref.added,ref.replaced]);
  assert.notEqual(ref.initial,ref.afterSet,"setSecureContext must change the default identity");
  assert.deepEqual(ref.held,[ref.initial,ref.initial],"existing connections must be unaffected");
  assert.equal(ref.added,ref.initial,"addContext with default options must restore the default identity");
  assert.equal(ref.replaced,ref.afterSet,"addContext with a SecureContext must select the second identity");
  assert.deepEqual(ref.emptyName,["Error","ERR_TLS_REQUIRED_SERVER_NAME"]);
  assert.equal(ref.prelisten,ref.afterSet);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(ref).length}));
} finally {rmSync(dir,{recursive:true,force:true})}
