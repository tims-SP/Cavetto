// Spec: docs/specs/node-compat.md
// Compare the real public entry points without provider-specific test helpers.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-prime-"));
const probe=join(dir,"prime.cjs");
const script=String.raw`{
  const c=process.getBuiltinModule("crypto");
  const report=payload=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
    if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  async function compare(){
    const cases=[[32,{}],[64,{bigint:true}],[64,{add:12n,rem:11n}],
      [80,{add:5n,bigint:true}],[64,{safe:true,add:5n,bigint:true}],
      [40,{add:65536n,rem:1n,bigint:true}],[4,{add:15n,rem:13n,bigint:true}]];
    const results=[];
    for(const [size,opts] of cases){
      let sync=true;
      const promise=new Promise((resolve,reject)=>c.generatePrime(size,opts,(err,result)=>{
        if(sync||err!==undefined)reject(err||Error("sync callback"));else resolve(result);
      }));
      sync=false;
      for(const value of [c.generatePrimeSync(size,opts),await promise]){
        const n=typeof value==="bigint"?value:BigInt("0x"+Buffer.from(value).toString("hex"));
        results.push([opts.bigint?typeof value==="bigint":value instanceof ArrayBuffer,
          c.checkPrimeSync(value,{checks:3}),n.toString(2).length===size,
          !opts.add||n%opts.add===(opts.rem??(opts.safe?3n:1n)),
          !opts.safe||c.checkPrimeSync((n-1n)/2n)]);
      }
    }
    const checked=[0n,1n,2n,3n,4n,57n,65537n,Buffer.of(0,0,17),Buffer.alloc(0)].map(v=>c.checkPrimeSync(v));
    const data=Uint8Array.of(0,23,1);
    const pending=new Promise((resolve,reject)=>c.checkPrime(new DataView(data.buffer,1,1),
      (err,isPrime)=>err?reject(err):resolve(isPrime)));
    data[1]=24;
    checked.push(await pending);
    const errors=[];
    for(const fn of [()=>c.generatePrimeSync(1),()=>c.generatePrimeSync(5,{safe:true}),
        ()=>c.generatePrimeSync(0),()=>c.checkPrimeSync(-1n),()=>c.checkPrimeSync("3"),
        ()=>c.generatePrimeSync(32,{rem:7n,add:7n})]){
      try{fn();errors.push(null)}catch(e){errors.push([e.name,e.code??null])}
    }
    return {results,checked,errors};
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
  assert.equal(ref.results.length,14);
  for(const row of ref.results)assert.ok(row.every(Boolean));
  assert.deepEqual(ref.checked,[false,false,true,true,false,false,true,true,false,true]);
  assert.ok(ref.errors.every(Array.isArray));
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",generated:14,checked:10,errors:6}));
} finally {rmSync(dir,{recursive:true,force:true})}
