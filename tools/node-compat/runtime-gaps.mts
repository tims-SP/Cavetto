// Spec: docs/specs/node-compat.md
// Compare observable API names, types and prototype properties in a real realm.
// A present name is not evidence of behavioral conformance.
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from "node:fs";
import {spawnSync} from "node:child_process";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
const [, , executable] = process.argv;
if (!executable) throw Error("Expected path to node_async");
const here = import.meta.dirname;
type Member = {kind:string; prototype_members?: string[]};
type Builtin = {exports: Record<string,Member>};
const ref: {modules:Record<string,Builtin>; reference_node_version:string} =
  JSON.parse(readFileSync(join(here,"../../docs/evidence/node-api-reference-v24.24.0.json"),"utf8"));
const engines = ["v8","vm","inspector","inspector/promises"];
const modules = Object.fromEntries(Object.entries(ref.modules).filter(([id])=>!id.startsWith("_") && !engines.includes(id)));
const source = `{
  const ref = ${JSON.stringify(modules)};
  const results = [];
  for (const [name, spec] of Object.entries(ref)) {
    const api=globalThis.__cavettoNodeModules[name];
    const blockedPrototypeMembers=[];
    const missing=[], typeDifferences=[], missingPrototypeMembers=[], unreadable=[];
    for (const [key, field] of Object.entries(spec.exports)) {
      if (!api || !Object.hasOwn(api,key)) {
        missing.push(key);
        for (const member of field.prototype_members || []) {
          blockedPrototypeMembers.push({key,member});
        }
        continue;
      }
      try {
        const exported=api[key];
        const kind=exported===null?'null':typeof exported;
        if (kind!==(field.kind==='class'?'function':field.kind)) {
          typeDifferences.push({key,expected:field.kind,actual:kind});
        }
        for(const member of field.prototype_members||[]){
          if (!exported?.prototype || !(member in exported.prototype)) missingPrototypeMembers.push(key+'.'+member);
        }
      } catch(error) {unreadable.push({key,error:String(error)})}
    }
    results.push({name,registered:!!api,total:Object.keys(spec.exports).length,missing,typeDifferences,missingPrototypeMembers,blockedPrototypeMembers,unreadable});
  }
  cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','',JSON.stringify({status:'PASS',results})],['insert',1,2,null]]));
}`;
const temp=mkdtempSync(join(tmpdir(),"cavetto-runtime-gaps-"));
try {
  const probe=join(temp,"inventory.js");
  writeFileSync(probe,source);
  const run=spawnSync(resolve(executable),[join(here,"dist/bootstrap.js"),probe,temp],
    {encoding:"utf8",timeout:15000,env:{...process.env,BENCH_DENY:"1"}});
  const output=run.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  if(!output || run.status!==0)throw Error(run.error?.message||run.stderr||"No runtime report");
  const rows: {name:string;registered:boolean;total:number;missing:string[];typeDifferences:unknown[];
    missingPrototypeMembers:string[];blockedPrototypeMembers:{key:string;member:string}[];unreadable:unknown[]}[] = JSON.parse(output).results;
  if(rows.length!==Object.keys(modules).length)throw Error("Incomplete scan");
  const counts={modules:rows.length,registered:rows.filter(r=>r.registered).length,
    topLevel:rows.reduce((n,r)=>n+r.total,0),missing:rows.reduce((n,r)=>n+r.missing.length,0),
    typeDifferences:rows.reduce((n,r)=>n+r.typeDifferences.length,0),
    missingPrototypeMembers:rows.reduce((n,r)=>n+r.missingPrototypeMembers.length,0),
    blockedPrototypeMembers:rows.reduce((n,r)=>n+r.blockedPrototypeMembers.length,0),
    unreadable:rows.reduce((n,r)=>n+r.unreadable.length,0)};
  console.log(JSON.stringify({reference:ref.reference_node_version,excludedModules:engines,counts,rows},null,2));
} finally {rmSync(temp,{recursive:true,force:true});}
