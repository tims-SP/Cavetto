// Spec: docs/specs/node-compat.md
// Compare TLSSocket.exportKeyingMaterial on real loopback handshakes.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-export-"));
const probe=join(dir,"export.cjs");
const chainCert=read(join(keys,"leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"intermediate-ca.pem"));
const chainKeyPath=join(keys,"leaf-from-intermediate-key.pem");
const chainCA=read(join(keys,"fake-startcom-root-cert.pem"));
writeFileSync(probe,String.raw`{
  const tls=process.getBuiltinModule("tls");
  const fs=process.getBuiltinModule("fs");
  const native=typeof cavettoEmit==="function";
  const options=native?{}:{cert:${JSON.stringify(chainCert)},key:fs.readFileSync(${JSON.stringify(chainKeyPath)})};
  const result={};
  const record=(name,fn)=>{
    try{result[name]=fn()??null}
    catch(e){result[name]=[e.name,e.code??null,e.message]}
  };
  const fail=where=>e=>{throw new Error(where+": "+(e&&e.code||e&&e.message||e))};
  const finish=()=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  // 1. Validation on an unconnected TLSSocket, before any handshake.
  const pre=new tls.TLSSocket();
  record("preLengthZero",()=>pre.exportKeyingMaterial(0,"label"));
  record("preLengthNegative",()=>pre.exportKeyingMaterial(-1,"label"));
  record("preLengthTooLarge",()=>pre.exportKeyingMaterial(4294967296,"label"));
  record("preLengthFraction",()=>pre.exportKeyingMaterial(1.5,"label"));
  record("preLengthString",()=>pre.exportKeyingMaterial("1","label"));
  record("preLabelNumber",()=>pre.exportKeyingMaterial(16,1));
  record("preContextString",()=>pre.exportKeyingMaterial(16,"label","ctx"));
  record("preContextNumber",()=>pre.exportKeyingMaterial(16,"label",1));
  record("preContextNull",()=>pre.exportKeyingMaterial(16,"label",null));
  record("preValid",()=>pre.exportKeyingMaterial(16,"label"));
  // 2. One real handshake; both peers export on the same connection.
  // Keying material never leaves this fixture: buffers stay local and only
  // booleans, lengths, and public errors are recorded.
  let local,peer;
  const server=tls.createServer(options,s=>{
    s.on("error",fail("server"));
    const base=s.exportKeyingMaterial(32,"label");
    const ctx=s.exportKeyingMaterial(32,"label",Buffer.from("ctx"));
    const other=s.exportKeyingMaterial(32,"other");
    const again=s.exportKeyingMaterial(32,"label");
    peer=[base,ctx,other];
    result.serverExportLength=base.length;
    result.serverExportDeterministic=base.equals(again);
    result.serverExportContextDiffers=!base.equals(ctx);
    result.serverExportLabelDiffers=!base.equals(other);
    result.serverExportBuffer=Buffer.isBuffer(base);
    result.serverExportOneByte=s.exportKeyingMaterial(1,"label").length;
    result.serverExportMaxSmall=s.exportKeyingMaterial(64,"label").length;
    result.serverExportDataView=s.exportKeyingMaterial(16,"label",new DataView(new ArrayBuffer(3))).length;
    result.serverExportUint8Array=s.exportKeyingMaterial(16,"label",new Uint8Array([1,2,3])).length;
    result.serverExportUint16Array=s.exportKeyingMaterial(16,"label",new Uint16Array([1,2])).length;
    result.serverExportEmptyContext=s.exportKeyingMaterial(16,"label",Buffer.alloc(0)).length;
    s.end("ok");
  });
  server.on("error",fail("server"));
  server.listen(0,"127.0.0.1",()=>{
    const port=server.address().port;
    let secure=false,payload="";
    const s=tls.connect({host:"127.0.0.1",port,ca:${JSON.stringify(chainCA)},servername:"localhost"},()=>{
      secure=true;
      const base=s.exportKeyingMaterial(32,"label");
      const ctx=s.exportKeyingMaterial(32,"label",Buffer.from("ctx"));
      const other=s.exportKeyingMaterial(32,"other");
      const again=s.exportKeyingMaterial(32,"label");
      local=[base,ctx,other];
      result.clientExportLength=base.length;
      result.clientExportDeterministic=base.equals(again);
      result.clientExportContextDiffers=!base.equals(ctx);
      result.clientExportLabelDiffers=!base.equals(other);
      result.clientExportBuffer=Buffer.isBuffer(base);
      result.clientExportOneByte=s.exportKeyingMaterial(1,"label").length;
      result.clientExportDataView=s.exportKeyingMaterial(16,"label",new DataView(new ArrayBuffer(3))).length;
      result.clientExportUint8Array=s.exportKeyingMaterial(16,"label",new Uint8Array([1,2,3])).length;
      result.clientExportUint16Array=s.exportKeyingMaterial(16,"label",new Uint16Array([1,2])).length;
      result.clientExportEmptyContext=s.exportKeyingMaterial(16,"label",Buffer.alloc(0)).length;
      s.resume();
    });
    s.on("data",chunk=>{payload+=chunk.toString("utf8")});
    s.on("error",fail("client"));
    s.once("close",()=>{
      result.agreement=local.every((bytes,i)=>bytes.equals(peer[i]));
      result.handshake=secure;
      result.payload=payload;
      // 3. Destroyed socket must reject export.
      record("destroyedExport",()=>s.exportKeyingMaterial(16,"label"));
      server.close(finish);
    });
  });
}`);
function run(command:string,args:string[]) {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:12000,
    env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:chainCA,
      BENCH_SERVER_CERT:chainCert,BENCH_SERVER_KEY:read(chainKeyPath)}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(-650));
  return JSON.parse(JSON.parse(line).payload);
}
try {
  const ref=run(process.execPath,[probe]);
  const actual=run(resolve(exe!),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.equal(ref.handshake,true,"reference handshake did not complete");
  assert.equal(ref.payload,"ok","reference payload mismatch");
  assert.deepEqual(actual,ref);
  assert.equal(ref.agreement,true);
  assert.equal(ref.clientExportDeterministic,true,"client export must be deterministic");
  assert.equal(ref.serverExportDeterministic,true,"server export must be deterministic");
  assert.equal(ref.clientExportContextDiffers,true,"context must change the client export");
  assert.equal(ref.serverExportContextDiffers,true,"context must change the server export");
  assert.equal(ref.clientExportLabelDiffers,true,"label must change the client export");
  assert.equal(ref.serverExportLabelDiffers,true,"label must change the server export");
  assert.equal(ref.clientExportLength,32);
  assert.equal(ref.serverExportLength,32);
  assert.equal(ref.clientExportOneByte,1);
  assert.equal(ref.serverExportOneByte,1);
  assert.equal(ref.serverExportMaxSmall,64);
  assert.equal(ref.clientExportBuffer,true);
  assert.equal(ref.serverExportBuffer,true);
  assert.equal(ref.clientExportDataView,16);
  assert.equal(ref.serverExportDataView,16);
  assert.equal(ref.clientExportUint8Array,16);
  assert.equal(ref.serverExportUint8Array,16);
  assert.equal(ref.clientExportUint16Array,16);
  assert.equal(ref.serverExportUint16Array,16);
  assert.equal(ref.clientExportEmptyContext,16);
  assert.equal(ref.serverExportEmptyContext,16);
  assert.deepEqual(ref.preLengthZero,["RangeError","ERR_OUT_OF_RANGE",'The value of "length" is out of range. It must be >= 1 && <= 4294967295. Received 0']);
  assert.deepEqual(ref.preContextString,["TypeError","ERR_INVALID_ARG_TYPE",'The "context" argument must be an instance of Buffer, TypedArray, or DataView. Received type string (\'ctx\')']);
  assert.deepEqual(ref.preValid,["Error","ERR_TLS_INVALID_STATE","TLS socket connection must be securely established"]);
  assert.ok(Array.isArray(ref.destroyedExport),"destroyed export must report an error");
  assert.deepEqual(ref.destroyedExport,["TypeError",null,"Cannot read properties of null (reading 'exportKeyingMaterial')"]);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(ref).length}));
} finally {rmSync(dir,{recursive:true,force:true})}
