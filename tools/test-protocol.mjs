import vm from "node:vm";
import fs from "node:fs";
import {resetScene,makeNode,attach,detach,changeText,setAttr,
  setListener,dispatchEvent,flush,findById,emitMotion,emitSharedTransition} from "../shared/scene.js";
const root=resetScene(),n=makeNode("element","label"),text=makeNode("text","","A");
setAttr(n,"id","probe");attach(root,n);attach(n,text);changeText(text,"B");
emitMotion(n,{trackId:"probe-fade",channel:"opacity",from:0,to:1,spring:"snappy"});
emitSharedTransition({sharedId:"hero",sourceElementId:"probe",targetElementId:"probe-detail",preset:"smooth"});
const a=makeNode("element","row"),b=makeNode("element","row");
attach(root,a);attach(root,b);attach(root,b,b);  // must not detach its own anchor
attach(root,b,a);
if(root.children[0]!==n||root.children[1]!==b||root.children[2]!==a)throw Error("Keyed reorder malformed");
let clicked=0;
const onClick=()=>clicked++;
setListener(n,"click",onClick,true);
dispatchEvent("probe");
if(clicked!==1)throw Error("Event roundtrip malformed");
const batch=flush();
if(!batch.every(Array.isArray)||!batch.some(x=>x[0]==="event")||!batch.some(x=>x[0]==="motion"&&x[2]?.op==="submit_track")||!batch.some(x=>x[0]==="motion"&&x[2]?.op==="shared_transition"))throw Error("Protocol malformed");
if(findById(root,"probe")!==n)throw Error("Lookup malformed");
let cycleFailed=false;
try{attach(n,root);}catch(_){cycleFailed=true;}
if(!cycleFailed)throw Error("Cycle was accepted");
// Listener unsubscribe + detached target dispatch checks
setListener(n,"click",onClick,false);
let unsubFailed=false;
try{dispatchEvent("probe");}catch(_){unsubFailed=true;}
if(!unsubFailed||clicked!==1)throw Error("Unsubscribed listener should not fire");
detach(n);
if(findById(root,"probe")!==null)throw Error("Removal malformed");
let missingFailed=false;
try{dispatchEvent("probe");}catch(_){missingFailed=true;}
if(!missingFailed)throw Error("Detached target dispatch should throw");
const extra=flush();
if(!extra.some(x=>x[0]==="remove"&&x[1]===root.id&&x[2]===n.id))throw Error("Remove op missing");

// Cross-framework semantic & matched-step parity when bundles are built
if(fs.existsSync("dist/svelte.js")&&fs.existsSync("dist/solid.js")){
  const runBundle=async (file)=>{
    const batches=[], logs=[];
    const ctx=vm.createContext({
      console:{log:(m)=>logs.push(String(m)),warn:()=>{},error:()=>{}},
      queueMicrotask:(cb)=>Promise.resolve().then(cb),
      setTimeout:(cb)=>{cb();return 0;}, clearTimeout:()=>{},
      requestAnimationFrame:(cb)=>{cb(Date.now());return 0;}, cancelAnimationFrame:()=>{},
      cavettoEmit:(raw)=>batches.push(JSON.parse(raw)),
    });
    ctx.globalThis=ctx;
    vm.runInContext(fs.readFileSync(file,"utf8"),ctx);
    await new Promise((r)=>setImmediate(r));
    const benchLine=logs.find((l)=>l.startsWith("BENCH_RESULT:"));
    if(!benchLine)throw Error(file+" missing BENCH_RESULT");
    const bench=JSON.parse(benchLine.slice("BENCH_RESULT:".length));
    const beforeMatched=batches.length;
    for(let s=1;s<=4;s++)await ctx.__cavettoMatchedStep(s);
    const matchedBatches=batches.slice(beforeMatched);
    return {scene:bench.scene,matchedBatches};
  };
  const normalizeScene=(node)=>{
    if(!node||node.type==="text")return node?{type:"text",text:String(node.text??"")}:node;
    if(node.type==="comment")return null;
    const outChildren=[];
    for(const child of node.children||[]){
      const norm=normalizeScene(child);
      if(!norm)continue;
      if(norm.type==="text"){
        const prev=outChildren[outChildren.length-1];
        if(prev&&prev.type==="text"){
          prev.text+=norm.text;
        }else if(norm.text.trim().length>0){
          outChildren.push({type:"text",text:norm.text});
        }
      }else{
        outChildren.push(norm);
      }
    }
    return {
      type:node.type,
      name:node.name,
      attrs:node.attrs,
      children:outChildren,
    };
  };
  const fws = ["svelte", "solid", "vue", "react"].filter((f) => fs.existsSync(`dist/${f}.js`));
  const baseline = await runBundle(`dist/${fws[0]}.js`);
  const baseSceneJson = JSON.stringify(normalizeScene(baseline.scene));
  for (const fw of fws) {
    const res = fw === fws[0] ? baseline : await runBundle(`dist/${fw}.js`);
    if (JSON.stringify(normalizeScene(res.scene)) !== baseSceneJson) {
      throw Error(`${fws[0]} and ${fw} final scenes diverged`);
    }
    if (res.matchedBatches.length !== 4) {
      throw Error(`${fw}: expected 4 matched batches, got ${res.matchedBatches.length}`);
    }
    for (let i = 0; i < 4; i++) {
      if (res.matchedBatches[i].length !== 3) {
        throw Error(`${fw} matched batch ${i} op count mismatch: ${res.matchedBatches[i].length}`);
      }
      const types = res.matchedBatches[i].map((op) => op[0]).sort().join(",");
      if (types !== "attr,text,text") {
        throw Error(`${fw} matched op types mismatch: ${types}`);
      }
    }
  }
}
console.log("CAVETTO_MUTATION_PROTOCOL_OK");
