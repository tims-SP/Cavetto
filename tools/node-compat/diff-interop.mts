// Spec: docs/specs/node-compat.md
// Compare every edit including tie-breaking, not just the edit distance.
import {diff} from "node:util";
import {mkdtempSync, rmSync, writeFileSync} from "node:fs";
import {spawnSync} from "node:child_process";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";

const executable=process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async path and Node.js 24.24.0");
const words=[""];
for(let size=0;size<6;size++) {
  for(const word of words.slice()) if(word.length===size) words.push(word+"a",word+"b");
}
const reference:string[]=[];
for(const a of words) for(const b of words) {
  reference.push(JSON.stringify(diff(a,b)));
}
const root=mkdtempSync(join(tmpdir(),"cavetto-diff-"));
try {
  const probe=join(root,"compare.js");
  writeFileSync(probe,`{
    const {diff}=globalThis.__cavettoNodeModules.util;
    const inputs=${JSON.stringify(words)};
    const reference=${JSON.stringify(reference)};
    let cases=0;
    for(const a of inputs) for(const b of inputs) {
      if(JSON.stringify(diff(a,b))!==reference[cases++]) throw Error("Mismatch for "+JSON.stringify([a,b]));
    }
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],
      ["create",2,"text","",JSON.stringify({status:"PASS",cases})],["insert",1,2,null]]));
  }`);
  const run=spawnSync(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,root],
    {encoding:"utf8",timeout:15000,env:{...process.env,BENCH_DENY:"1"}});
  const output=run.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  if(run.status!==0 || !output) throw run.error ?? Error(run.stderr || "No diff result");
  const result=JSON.parse(output);
  if(result.status!=="PASS" || result.cases!==reference.length) throw Error(output);
  console.log(output);
} finally {rmSync(root,{recursive:true,force:true});}
