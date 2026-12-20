// Spec: docs/specs/node-compat.md
// Compare TLS ticket value (getTLSTicket) public behavior across Node.js 24.24.0
// and the actual host for real loopback TLS 1.2 and TLS 1.3 handshakes.
// Only predicate booleans and strings are recorded in JSON; no raw bytes, no
// ticket/session lengths, and no equality of provider-specific values is assumed.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-ticket-"));
const probe=join(dir,"ticket.cjs");
// Single default identity anchored in an explicit test CA.
const defaultCert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const defaultKeyPath=join(keys,"non-trusted-leaf-from-intermediate-key.pem");
const defaultKey=read(defaultKeyPath);
const defaultCA=read(join(keys,"ca1-cert.pem"));
try{
for(const version of ["TLSv1.2","TLSv1.3"]){
const script=String.raw`{
  const tls=process.getBuiltinModule("tls");
  const native=typeof cavettoEmit==="function";
  const cert=${JSON.stringify(defaultCert)};
  const key=${JSON.stringify(defaultKey)};
  const ca=${JSON.stringify(defaultCA)};
  const result={};
  const fail=where=>e=>{throw new Error(where+": "+(e&&e.code||e&&e.message||e))};
  const finish=()=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  const version=${JSON.stringify(version)};
  const options={minVersion:version,maxVersion:version};
  const server=tls.createServer({...options,key,cert},s=>{
    s.on("error",fail("server transport"));
    if(s.getTLSTicket()!==undefined)throw Error("server ticket");
    s.resume();
    s.end("body");
  });
  const rows=[];
  let firstTicket;
  const dial=(index,ticket)=>{
    const row={order:[]};
    rows.push(row);
    const s=tls.connect({...options,ca,host:"127.0.0.1",servername:"localhost",
      port:server.address().port,session:ticket});
    let initialTicket,initialSession;
    s.on("error",fail("client"));
    // Before secureConnect, at creation: getTLSTicket is observable.
    row.preSecureTicketType=typeof s.getTLSTicket();
    row.preSecureTicketNull=s.getTLSTicket()===null;
    row.preSecureSessionNull=s.getSession()===null;
    s.on("secureConnect",()=>{
      row.order.push("secure");
      // At secureConnect before any user event: ticket snapshot.
      initialTicket=s.getTLSTicket();
      initialSession=s.getSession();
      row.protocol=s.getProtocol();
      row.reused=s.isSessionReused();
      if(index===1)row.sameTicket=!!initialTicket&&initialTicket.equals(firstTicket);
      row.ticketBuffer=Buffer.isBuffer(initialTicket);
      row.ticketNonEmpty=Buffer.isBuffer(initialTicket)&&initialTicket.length>0;
      row.sessionBuffer=Buffer.isBuffer(initialSession);
      row.sessionNonEmpty=Buffer.isBuffer(initialSession)&&initialSession.length>0;
      row.ticketCopies=initialTicket!==null&&initialTicket!==s.getTLSTicket()&&Buffer.isBuffer(initialTicket)&&initialTicket.equals(s.getTLSTicket());
      row.ticketDistinctFromSession=Buffer.isBuffer(initialTicket)&&Buffer.isBuffer(initialSession)&&!initialTicket.equals(initialSession);
      row.sessionCopies=initialSession!==null&&initialSession!==s.getSession()&&Buffer.isBuffer(initialSession)&&initialSession.equals(s.getSession());
    });
    let eventTicket;
    s.on("session",value=>{
      row.order.push("session");
      if(!eventTicket){
        eventTicket=Buffer.from(value);
        row.sessionEventBuffer=Buffer.isBuffer(value);
        row.sessionEventNonEmpty=Buffer.isBuffer(value)&&value.length>0;
        row.eventCopiesGet=value!==s.getSession();
        row.getSessionMatchesEvent=Buffer.isBuffer(s.getSession())&&s.getSession().equals(value);
        const current=s.getTLSTicket();
        if(index===0)firstTicket=current;
        row.ticketChanged=!!current&&!current.equals(initialTicket??Buffer.alloc(0));
        row.distinctFromEvent=!!current&&!current.equals(value);
        if(current){
          const copy=s.getTLSTicket();
          copy[0]^=1;
          row.copyIndependent=current.equals(s.getTLSTicket());
        }
        // Buffer copy independence: mutate event buffer, session unaffected.
        const before=Buffer.from(s.getSession());
        value[0]^=1;
        row.eventIndependent=Buffer.isBuffer(s.getSession())&&s.getSession().equals(before);
        row.ticketIndependent=Buffer.isBuffer(s.getTLSTicket())&&s.getTLSTicket().equals(current);
      }
    });
    s.on("end",()=>row.order.push("end"));
    s.on("close",()=>{
      row.closed=s.getSession()===null;
      row.ticketAfterCloseNull=s.getTLSTicket()===null;
      if(index===0){
        if(!eventTicket)throw Error("missing first session");
        dial(1,eventTicket);
      }else if(index===1){
        dial(2,Buffer.alloc(32));
      }else server.close(()=>{unconnected();});
    });
    s.resume();
  };
  const unconnected=()=>{
    const s=new tls.TLSSocket();
    const before=s.getTLSTicket()===undefined;
    s.destroy();
    rows.push({before,after:s.getTLSTicket()===null});
    result.rows=rows;
    finish();
  };
  server.on("error",fail("server"));
  server.listen(0,"127.0.0.1",()=>dial(0));
}`;
function run(command:string,args:string[]) {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:20000,
    env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:defaultCA,
      BENCH_SERVER_CERT:defaultCert,BENCH_SERVER_KEY:defaultKey}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  const err=r.stderr??"";
  if(err.includes(defaultKey)||err.includes("BEGIN PRIVATE KEY")||err.includes("BEGIN RSA PRIVATE KEY"))
    assert.fail("raw secret in stderr");
  if(/\b[A-Za-z0-9+/]{40,}={0,2}\b/.test(err))
    assert.fail("possible raw session or secret bytes in stderr");
  assert.ok(r.status===0 && line,"ticket subprocess failed: "+r.status);
  const parsed=JSON.parse(JSON.parse(line).payload);
  // Guard: JSON must only contain booleans and strings, never raw bytes/lengths.
  const assertPredicateOnly=(value:unknown,path:string)=>{
    if(typeof value==="boolean"||typeof value==="string") return;
    if(Array.isArray(value)){value.forEach((v,i)=>assertPredicateOnly(v,path+"["+i+"]"));return;}
    if(value&&typeof value==="object"){
      for(const [k,v] of Object.entries(value)){
        assert.ok(k!=="length"&&k!=="byteLength"&&k!=="buf"&&k!=="raw",
          "disallowed raw field "+path+"."+k);
        assertPredicateOnly(v,path+"."+k);
      }
      return;
    }
    assert.fail("non-predicate value at "+path+": "+typeof value);
  };
  assertPredicateOnly(parsed,"payload");
  return parsed as {rows:Array<Record<string,unknown>>};
}
writeFileSync(probe,script);
const ref=run(process.execPath,[probe]);
assert.deepEqual(ref.rows.map(row=>row.reused).slice(0,3),[false,true,false]);
assert.equal(ref.rows[0]?.ticketBuffer,version==="TLSv1.2");
assert.equal(ref.rows[0]?.ticketChanged,version==="TLSv1.3");
assert.equal(ref.rows[1]?.sameTicket,true);
assert.equal(ref.rows[0]?.distinctFromEvent,true);
assert.equal(ref.rows[0]?.copyIndependent,true);
assert.equal(ref.rows[0]?.ticketIndependent,true);
assert.equal(ref.rows[0]?.ticketAfterCloseNull,true);
assert.deepEqual(ref.rows[3],{before:true,after:true});
const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
assert.deepEqual(actual,ref);
}
console.log(JSON.stringify({status:"PASS",cases:6}));
}finally{rmSync(dir,{recursive:true,force:true})}
