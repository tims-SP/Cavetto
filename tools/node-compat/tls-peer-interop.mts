// Spec: docs/specs/node-compat.md
// Run identical certificate observations on two real loopback handshakes.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const local=resolve(import.meta.dirname,"../../crates/cavetto-spidermonkey/tests/fixtures/node-tls");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-peer-"));
const probe=join(dir,"peer.cjs");
function compare(chain:boolean) {
  const cert=chain?read(join(keys,"leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"intermediate-ca.pem")):read(join(local,"server.pem"));
  const keyPath=chain?join(keys,"leaf-from-intermediate-key.pem"):join(local,"server-key.pem");
  const ca=chain?read(join(keys,"fake-startcom-root-cert.pem")):read(join(local,"ca.pem"));
  const samples=["agent1-cert.pem","ec-cert.pem","rsa_cert.crt"].map(f=>read(join(keys,f)));
  const escaped=join(keys,"../x509-escaping");
  const identities=[
    [join(local,"wildcards.pem"),"checkHost",[
      "www.example.com","a.b.example.com","example.com","WWW.EXAMPLE.COM",
      "host.my.test","host2.my.test","bigcity.some.test","city.some.test",
      "name.invalid","invalid","*.example.com","foo.example.com.",
      ".example.com",".com","a_b.example.com","xn--abc.example.com",
    ]],
    ["agent1-cert.pem","checkHost",["agent1","AGENT1","agent1.","agent2","","agent1\0","agent\0x",false]],
    ["agent1-cert.pem","checkEmail",["ry@tinyclouds.org","ry@TINYCLOUDS.ORG","RY@tinyclouds.org","other@example.com","a\0b",1]],
    ["incorrect_san_correct_subject-cert.pem","checkHost",["good.example.com","evil.example.com",".example.com",".com","EVIL.EXAMPLE.COM"]],
    ["irrelevant_san_correct_subject-cert.pem","checkHost",["good.example.com","1.2.3.4"]],
    ["irrelevant_san_correct_subject-cert.pem","checkIP",["1.2.3.4","1.2.3.5","01.2.3.4","1.2.3.4\0","fe80::1%eth0","::","[::1]","",false]],
    [join(escaped,"alt-12-cert.pem"),"checkIP",["a0b:c0d:e0f::7a7b:7c7d","A0B:C0D:E0F:0:0:0:7A7B:7C7D","::1"]],
    [join(escaped,"alt-13-cert.pem"),"checkEmail",["foo@EXAMPLE.COM","FOO@example.com","foo@example.com"]],
    [join(escaped,"alt-14-cert.pem"),"checkHost",["good.example.com"]],
  ] as const;
  const queries=identities.map(([file,method,values])=>[read(resolve(keys,file)),method,values]);
  writeFileSync(probe,String.raw`{
    const tls=process.getBuiltinModule("tls"),crypto=process.getBuiltinModule("crypto");
    const native=typeof cavettoEmit==="function";
    const options=native?{}:{cert:${JSON.stringify(cert)},key:process.getBuiltinModule("fs").readFileSync(${JSON.stringify(keyPath)})};
    const result={};
    const queries=${JSON.stringify(queries)};
    result.names=[];
    for(const [pem,method,values] of queries){
      const x=new crypto.X509Certificate(pem);
      for(const value of values)for(const opts of [undefined,{subject:"default"},{subject:"always"},{subject:"never"},
          {singleLabelSubdomains:true},{wildcards:false},{partialWildcards:false},{multiLabelWildcards:true},
          null,[],{subject:"invalid"},{subject:1},{wildcards:1},{partialWildcards:""},{multiLabelWildcards:null},{singleLabelSubdomains:0}]){
        try{result.names.push(x[method](value,opts)??null)}
        catch(e){result.names.push([e.name,e.code])}
      }
    }
    const view=x=>{
      if(!x?.raw)return x;
      const {raw,pubkey,issuerCertificate,...data}=x;
      const hash=b=>b&&crypto.createHash("sha256").update(b).digest("hex");
      return {...data,raw:hash(raw),pubkey:hash(pubkey),nullProto:Object.getPrototypeOf(x.subject)===null};
    };
    result.samples=${JSON.stringify(samples)}.map(pem=>{
      const x=new crypto.X509Certificate(pem);
      return [x.infoAccess,view(x.toLegacyObject())];
    });
    const observe=s=>{
      const cert=s.getPeerX509Certificate(), local=s.getX509Certificate();
      const cipher=s.getCipher();
      return {
        protocol:s.getProtocol(), cipher, group:s.getEphemeralKeyInfo(),
        available:cipher&&tls.getCiphers().includes(cipher.name.toLowerCase()),
        peer:view(s.getPeerCertificate()),self:view(s.getCertificate()),
        cert:cert?.subject, issuer:cert?.issuerCertificate?.subject,
        root:cert?.issuerCertificate?.issuerCertificate?.subject, local:local?.subject
      };
    };
    const server=tls.createServer(options,s=>{
      result.server=observe(s);
      s.end("ok");
    });
    server.listen(0,"127.0.0.1",()=>{
      const s=tls.connect({host:"127.0.0.1",port:server.address().port,ca:${JSON.stringify(ca)},
        ...(${chain}?{servername:"localhost"}:{}),...(native?{}:{ecdhCurve:"secp384r1"})},()=>{
        result.client=observe(s);
        const peer=s.getPeerCertificate(true);
        result.path=[];
        for(let x=peer;x&&result.path.length<5;x=x.issuerCertificate){
          result.path.push([x.subject,x===x.issuerCertificate]);
          if(x===x.issuerCertificate)break;
        }
        peer.raw.fill(0);
        peer.subject.CN="changed";
        result.again=view(s.getPeerCertificate());
        s.resume();
      });
      result.before=observe(s);
      s.once("close",()=>{
        result.after=observe(s);
        if (native) {
          // Cavetto requires a fresh TLS handshake instead of net.Socket reuse.
          for (const socket of [s, new tls.TLSSocket()]) {
            let code;
            try {
              socket.connect({host: "127.0.0.1", port: server.address().port});
            } catch (error) {
              code = error.code;
            }
            if (code !== "ENOTSUP" || socket.connecting || socket.getPeerX509Certificate()) {
              throw Error("Unexpected TLS reconnect or stale peer identity");
            }
            socket.destroy();
          }
        }
        server.close(()=>{
          const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
          if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
          else console.log("result="+line);
        });
      });
    });
  }`);
  function run(command:string,args:string[]) {
    const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:12000,
      env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:ca,BENCH_SERVER_CERT:cert,BENCH_SERVER_KEY:read(keyPath)}});
    const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
    assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(-650));
    return JSON.parse(JSON.parse(line).payload);
  }
  const ref=run(process.execPath,[probe]);
  const actual=run(resolve(exe!),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.equal(ref.path.length,chain?3:2);
  assert.deepEqual(ref.again,ref.client.peer);
  assert.equal(ref.client.available,true);
  assert.equal(ref.names.length,848);
  assert.deepEqual(actual,ref);
  return actual.path.length;
}
try {
  console.log(JSON.stringify({status:"PASS",queries:848,depths:[compare(false),compare(true)]}));
} finally {rmSync(dir,{recursive:true,force:true})}
