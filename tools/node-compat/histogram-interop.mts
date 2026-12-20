// Spec: docs/specs/node-compat.md
// Round-trip real Node 24 CBOR in both directions, including precision
// transitions where the bucket's raw extremum differs from its upper edge.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import * as perf from "node:perf_hooks";

interface Histogram {
  record(value:number):void;
  export(): Uint8Array;
  toJSON(): Record<string,unknown>;
  percentile(p:number):number;
}
const {createHistogram, importHistogram}=perf as unknown as {
  createHistogram(options:object): Histogram; importHistogram(data: Uint8Array): Histogram;
};
const executable=process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async path and Node.js 24.24.0");
const inputs=[];
for (const figures of [1,2,3,4,5]) {
  for (const lowest of [1,4,127]) {
    const options={lowest,highest:2**34,figures};
    const values=[127,128,255,257,1234567,6543210];
    for (let shift=9;shift<=33;shift+=3) values.push(2**shift-1,2**shift,2**shift+1);
    const h=createHistogram(options);
    for(const v of values) h.record(v);
    inputs.push({options,values,bytes:Buffer.from(h.export()).toString("base64")});
  }
}
const dir=mkdtempSync(join(tmpdir(),"cavetto-hdr-"));
try {
  const probe=join(dir,"histogram.js");
  writeFileSync(probe,`{
    const {createHistogram,importHistogram}=process.getBuiltinModule("perf_hooks");
    const results=${JSON.stringify(inputs)}.map(({options,values,bytes})=>{
      const fresh=createHistogram(options);
      for(const v of values)fresh.record(v);
      const imported=importHistogram(Buffer.from(bytes,"base64"));
      const summary=h=>[h.count,h.min,h.max,String(h.mean),String(h.stddev),h.percentile(50),h.percentile(99)];
      return [Buffer.from(fresh.export()).toString("base64"),summary(fresh),summary(imported)];
    });
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],
      ["create",2,"text","",JSON.stringify({status:"PASS",results})],["insert",1,2,null]]));
  }`);
  const run=spawnSync(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,dir],
    {encoding:"utf8",timeout:15000,env:{...process.env,BENCH_DENY:"1"}});
  const line=run.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  if(run.status!==0 || !line) throw run.error ?? Error(run.stderr || "Missing histogram comparison");
  const {results}=JSON.parse(line) as {results:Array<[string,unknown[],unknown[]]>};
  assert.equal(results.length,inputs.length);
  for(const [i,[bytes,fresh,imported]] of results.entries()) {
    const h=importHistogram(Buffer.from(bytes,"base64"));
    const {count,min,max,mean,stddev}=h.toJSON();
    const expected=[count,min,max,String(mean),String(stddev),h.percentile(50),h.percentile(99)];
    assert.deepEqual(fresh,expected);
    assert.deepEqual(imported,expected);
    assert.equal(bytes,inputs[i]!.bytes,"CBOR layout "+i);
  }
  console.log(JSON.stringify({status:"PASS",cases:results.length}));
} finally {rmSync(dir,{recursive:true,force:true});}
