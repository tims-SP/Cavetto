import vm from "node:vm";
import fs from "node:fs";
import assert from "node:assert/strict";
import {resetScene,makeNode,attach,detach,changeText,setAttr,
  setListener,swapListener,dispatchEvent,dispatchHostEvent,isCurrentEvent,flush,findById,findByNumericId,
  emitMotion,emitSharedTransition,registerMotionIdentity,registerMotionGroup,registerSharedElement,evictMotionElement,nextGeneration} from "../shared/scene.js";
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

// Registration owns the Set, not the callback object. A frozen function may
// also be registered on another control without sharing subscription state.
{
  const button = makeNode("element", "button");
  setAttr(button, "id", "context");
  attach(root, button);
  flush();
  const events = [];
  const initial = Object.freeze(() => events.push("first"));
  const next = Object.preventExtensions(() => events.push("next"));
  const shared = new Proxy(() => events.push("shared"), {
    set() { throw Error("Listener registration mutated a callback"); },
    defineProperty() { throw Error("Listener registration decorated a callback"); },
  });
  const action = { publicId: "context", eventType: "contextmenu" };
  for (const invalid of [null, {}, "click"]) {
    assert.throws(() => setListener(button, "contextmenu", invalid), TypeError);
  }
  assert.deepEqual(flush(), []);
  setListener(button, "contextmenu", initial);
  setListener(button, "contextmenu", initial);
  assert.deepEqual(flush(), [["event", button.id, "contextmenu", true]]);
  assert(dispatchHostEvent(action));
  swapListener(button, "contextmenu", initial, next);
  assert.deepEqual(flush(), []);
  assert(dispatchHostEvent(action));
  swapListener(button, "contextmenu", next, shared);
  setListener(a, "click", shared);
  assert.deepEqual(flush(), [["event", a.id, "click", true]]);
  setListener(a, "click", shared, false);
  assert(dispatchHostEvent(action));
  setListener(button, "contextmenu", shared, false);
  assert.deepEqual(flush(), [["event", a.id, "click", false], ["event", button.id, "contextmenu", false]]);
  assert.equal(dispatchHostEvent(action), false);
  assert.deepEqual(events, ["first", "next", "shared"]);
  detach(button);
  flush();
}

// A native edit must be acknowledged only by the original, mounted input.
for(const kind of ["input","textarea"]){
  const field=makeNode("element",kind);
  attach(root,field);
  setAttr(field,"id","note");
  setAttr(field,"value","");
  let count=0;
  setListener(field,"input",ev=>{count++;setAttr(field,"value",ev.value);});
  flush();
  const edit={event_type:"input",target_node_id:field.id,public_id:"note",phase:"target",value:"甲",input_epoch:1};
  dispatchHostEvent(edit);
  assert.deepEqual(flush(),[["attr",field.id,"inputEpoch",1],["attr",field.id,"value","甲"]]);
  dispatchHostEvent({...edit,value:"甲乙",input_epoch:2});
  assert.deepEqual(flush(),[["attr",field.id,"inputEpoch",2],["attr",field.id,"value","甲乙"]]);
  dispatchHostEvent(edit);
  dispatchHostEvent({...edit,input_epoch:2});
  dispatchHostEvent({...edit,input_epoch:3,public_id:"wrong"});
  dispatchHostEvent({...edit,input_epoch:3,target_node_id:field.id+999,publicId:"note"});
  dispatchHostEvent({...edit,input_epoch:3.5});
  assert.equal(count,2);
  assert.deepEqual(flush(),[]);
  dispatchHostEvent({eventType:"input",publicId:"note",value:"legacy"});
  assert.deepEqual(flush(),[["attr",field.id,"value","legacy"]]);
  detach(field);
  dispatchHostEvent({...edit,input_epoch:4});
  assert.equal(count,3);
  flush();
}

// Numeric-only calls resolve once against the listener, including when it
// has no public identity. Changing the bubbling child cannot rename its owner.
{
  const button=makeNode("element","button"),icon=makeNode("element","label");
  attach(root,button);attach(button,icon);
  const events=[];
  setListener(button,"click",event=>events.push(event));
  const click={eventType:"click",targetNodeId:button.id};
  const bubble={...click,phase:"bubble",originNodeId:icon.id};
  assert(dispatchHostEvent(bubble));
  const anonymous=events.pop();
  setAttr(icon,"id","icon");
  assert(isCurrentEvent(anonymous));
  setAttr(button,"testId","save");
  assert.equal(isCurrentEvent(anonymous),false);
  assert(dispatchHostEvent(click));
  const named=events.pop();
  assert(isCurrentEvent(named));
  assert.equal(Object.hasOwn(named,"publicId"),false);
  setAttr(button,"id","save");
  assert(isCurrentEvent(named));
  setAttr(button,"id","delete");
  assert.equal(isCurrentEvent(named),false);
  assert.equal(dispatchHostEvent({...click,public_id:null}),false);
  assert.equal(dispatchHostEvent({...bubble,publicId:null}),false);
  assert(dispatchHostEvent(bubble));
  assert(isCurrentEvent(events.pop()));
  assert.equal(events.length,0);
  detach(button);flush();
}

// A delegate receives the logical target and its own currentTarget. New
// physical actions in the same delivery are independent of stopPropagation.
{
  const parent=makeNode("element","column"),child=makeNode("element","button"),other=makeNode("element","label");
  attach(root,parent);attach(parent,child);attach(root,other);
  const seen=[];
  const delegate=event=>seen.push([event.type,event.target,event.currentTarget]);
  for(const name of ["click","keydown"]){
    setListener(parent,name,delegate);
    const event={event_type:name,target_node_id:parent.id,origin_node_id:child.id,phase:"bubble"};
    assert.equal(dispatchHostEvent(event),true);
    assert.deepEqual(seen.shift(),[name,child,parent]);
    assert.equal(dispatchHostEvent({...event,origin_node_id:other.id}),false);
    setAttr(parent,"open",false);
    assert.equal(dispatchHostEvent(event),false);
    setAttr(parent,"open",true);
    dispatchHostEvent({...event,origin_node_id:99999});
    dispatchHostEvent({...event,phase:"target"});
    setAttr(child,"disabled",true);
    dispatchHostEvent(event);
    setAttr(child,"disabled",false);
    setAttr(parent,"hidden",true);
    dispatchHostEvent(event);
    setAttr(parent,"hidden",false);
    assert.equal(seen.length,0);
  }
  setListener(child,"click",event=>event.stopPropagation());
  const direct={target_node_id:child.id,event_type:"click",phase:"target"};
  const bubble={target_node_id:parent.id,event_type:"click",phase:"bubble",origin_node_id:child.id};
  dispatchHostEvent([direct,bubble,{target_node_id:parent.id,event_type:"click",phase:"target"}]);
  assert.deepEqual(seen.shift(),["click",parent,parent]);
  dispatchHostEvent([direct,{...bubble,origin_node_id:undefined}]);
  assert.equal(seen.length,0);
  setListener(child,"keydown",()=>detach(child));
  dispatchHostEvent([{...direct,event_type:"keydown"},{...bubble,event_type:"keydown"}]);
  assert.equal(seen.length,0);
  assert.equal(dispatchHostEvent({target_node_id:other.id,event_type:"click"}),false);
  detach(parent);detach(other);flush();
}

// Cached JSX may disappear for a full batch and return much later. A host has
// already retired the old subtree, including listeners and text descendants.
{
  const panel=makeNode("element","column"), action=makeNode("element","button");
  const caption=makeNode("text","","First");
  let clicks=0;
  setAttr(action,"id","again");
  setListener(action,"click",()=>clicks++);
  attach(action,caption);
  attach(panel,action);
  assert.deepEqual(flush(),[],"unmounted JSX was published");
  emitMotion(action,{trackId:"before-mount",channel:"opacity",from:0,to:1});
  attach(root,panel);
  const first=flush();
  const created=first.findIndex(op=>op[0]==="create"&&op[1]===action.id);
  const motion=first.findIndex(op=>op[0]==="motion"&&op[1]===action.id);
  assert(created>=0 && motion>created);
  const click={target_node_id:action.id,public_id:"again",event_type:"click"};
  assert(dispatchHostEvent(click));
  for(let i=1;i<=4;i++){
    const shown = root.children;
    assert.equal(root.children, shown, "an unchanged tree reuses its child snapshot");
    detach(panel);
    assert.deepEqual(flush(),[["remove",root.id,panel.id]]);
    // Check before another read of children can silently rebuild the cache.
    assert.ok(!root._children?.includes(panel), "the parent still retains the detached subtree");
    assert.ok(shown.includes(panel), "detaching must not edit a previously returned snapshot");
    const hidden = root.children;
    assert.ok(!hidden.includes(panel));
    for(const node of [panel,action,caption])assert.equal(findByNumericId(node.id),null);
    assert.equal(dispatchHostEvent(click),false);
    changeText(caption,"Hidden edit "+i);
    setAttr(action,"label","Read "+i);
    assert.deepEqual(flush(),[],"hidden updates referenced disposed nodes");
    attach(root,panel);
    assert.ok(root.children.includes(panel));
    assert.ok(!hidden.includes(panel), "reattaching must not edit the hidden snapshot");
    assert.deepEqual(flush(),[
      ["create",panel.id,"element","column",""],
      ["create",action.id,"element","button",""],
      ["attr",action.id,"id","again"],
      ["attr",action.id,"label","Read "+i],
      ["event",action.id,"click",true],
      ["insert",panel.id,action.id,null],
      ["create",caption.id,"text","","Hidden edit "+i],
      ["insert",action.id,caption.id,null],
      ["insert",root.id,panel.id,null],
    ]);
    assert(dispatchHostEvent(click));
    assert.equal(clicks,i+1);
  }
  detach(action);
  attach(root,action);
  assert.deepEqual(flush(),[["remove",panel.id,action.id],["insert",root.id,action.id,null]]);
  const next=resetScene();
  assert.throws(()=>attach(next,panel),/another Scene/);
}

// A retained ref must not register, start or cancel motion on a reused ID.
{
  const previous = resetScene();
  const stale = makeNode("element", "panel");
  attach(previous, stale);
  flush();
  const scene = resetScene();
  const current = makeNode("element", "panel");
  assert.equal(current.id, stale.id);
  const animate = owner => {
    registerMotionIdentity(owner, { elementId: "panel" });
    emitMotion(owner, { elementId: "panel", trackId: "fade" });
    emitMotion(owner, { trackId: "fade", action: "cancel" });
  };
  const commands = () => flush().filter(([op]) => op === "motion").map(([, id, command]) => [id, command.op]);
  const expected = ["register_identity", "submit_track", "control_track"].map(op => [current.id, op]);
  animate(stale);
  attach(scene, current);
  assert.deepEqual(commands(), [], "old refs cannot queue motion for a new Scene");
  animate(stale);
  assert.deepEqual(commands(), [], "old refs cannot control the replacement node");
  animate(current.id);
  assert.deepEqual(commands(), expected, "numeric references still address the current Scene");
  detach(current);
  flush();
  animate(current);
  attach(scene, current);
  assert.deepEqual(commands(), expected, "same-Scene refs can bind before reattachment");
}

// A cached group follows its panel, not the lifetime of the JavaScript VM.
{
  const scene = resetScene();
  const node = makeNode("element", "panel");
  const groups = () => flush().filter(op => op[0] === "motion" && op[2].op === "register_group")
    .map(([, owner, {group}]) => [owner, group.group_id]);
  registerMotionGroup({ node, groupId: "early" });
  registerMotionGroup({ node, groupId: "settled" });
  assert.deepEqual(groups(), []);
  attach(scene, node);
  assert.deepEqual(groups(), [[node.id, "settled"]]);
  detach(node);
  attach(scene, node);
  assert.deepEqual(groups(), []);
  detach(node);
  flush();
  registerMotionGroup({ node, groupId: "updated" });
  assert.deepEqual(groups(), []);
  attach(scene, node);
  assert.deepEqual(groups(), [[node.id, "updated"]]);
  detach(node);
  flush();
  nextGeneration();
  attach(scene, node);
  assert.deepEqual(groups(), []);
  resetScene();
  registerMotionGroup({ node, groupId: "stale" });
  registerMotionGroup({ groupId: "global" });
  assert.deepEqual(groups(), [[null, "global"]]);
}

// Match automatic transitions against the final published Scene. An old
// owner must neither start a session nor remove a newer owner of the key.
{
  const scene = resetScene();
  const register = (id, sharedId, parent = scene, autoTransition) => {
    const node = makeNode("element", "panel");
    setAttr(node, "id", id);
    setAttr(node, "sharedId", sharedId);
    registerSharedElement(node, { sharedId, elementId: id, autoTransition });
    if (parent) attach(parent, node);
    return node;
  };
  const pairs = () => flush()
    .filter(op => op[0] === "motion" && op[2]?.op === "shared_transition")
    .map(([, , command]) => [command.source_element_id, command.target_element_id]);

  for (let i = 0; i < 128; i++) {
    const first = register(`item-${i}`, `book-${i}`);
    assert.deepEqual(pairs(), []);
    evictMotionElement(first, first.attrs.id);
    detach(first);
    flush();
    assert.equal(findByNumericId(first.id), null);
  }
  for (let i = 0; i < 128; i++) {
    const next = register(`new-${i}`, `book-${i}`);
    assert.deepEqual(pairs(), [], "retired identity started a transition");
    detach(next);
    flush();
  }

  const parent = makeNode("element", "panel");
  attach(scene, parent);
  const a = register("a", "hero", parent);
  assert.deepEqual(pairs(), []);
  detach(parent);
  const b = register("b", "hero");
  attach(scene, parent);
  assert.deepEqual(pairs(), [["a", "b"]], "same-batch move lost a live endpoint");
  evictMotionElement(a, "a");
  detach(parent);
  const c = register("c", "hero");
  assert.deepEqual(pairs(), [["b", "c"]], "old cleanup removed a replacement");
  detach(c);
  detach(b);
  register("d", "hero");
  assert.deepEqual(pairs(), [], "both previous endpoints detached in this batch");
  register("manual", "hero", scene, false);
  assert.deepEqual(pairs(), []);

  register("not-in-tree", "missing", null);
  register("real", "missing");
  assert.deepEqual(pairs(), []);
  const shell = makeNode("element", "panel");
  register("nested", "nested-key", shell);
  attach(scene, shell);
  flush();
  detach(shell);
  flush();
  register("other", "nested-key");
  assert.deepEqual(pairs(), [], "detached subtree retained its registered child");
  attach(scene, shell);
  assert.deepEqual(pairs(), [["other", "nested"]], "remounted child lost its shared declaration");
  const cached = register("cached", "cached-key", null);
  flush();
  attach(scene, cached);
  const identities = () => flush().filter(([, , op]) =>
    op?.op === "register_identity" && op.identity.element_id === "cached");
  assert.equal(identities().length, 1, "initial ref registered before its node was published");
  detach(cached);
  flush();
  attach(scene, cached);
  assert.equal(identities().length, 1, "cached JSX must restore its identity exactly once");
  detach(cached);
  flush();
  evictMotionElement(cached, "cached");
  attach(scene, cached);
  assert.equal(identities().length, 0, "disposed node restored an evicted declaration");
  const replaced = register("replaced", "before");
  flush();
  setAttr(replaced, "sharedId", "after");
  registerSharedElement(replaced, { sharedId: "after" });
  register("old-target", "before");
  register("new-target", "after");
  assert.deepEqual(pairs(), [["replaced", "new-target"]]);
  const renamed = register("renamed", "removed-attribute");
  flush();
  setAttr(renamed, "sharedId", null);
  register("different-target", "removed-attribute");
  assert.deepEqual(pairs(), [], "node without sharedId paired");
  const hidden = register("hidden", "opt-out");
  flush();
  registerSharedElement(hidden.id, { sharedId: "opt-out", autoTransition: false });
  register("manual-target", "opt-out");
  assert.deepEqual(pairs(), []);
  const active = register("active", "different");
  flush();
  evictMotionElement(active.id, "active");
  register("after-eviction", "different");
  assert.deepEqual(pairs(), []);
  nextGeneration();
  register("new-generation", "hero");
  assert.deepEqual(pairs(), []);
  const old = register("stale", "after-reset", resetScene());
  flush();
  const fresh = resetScene();
  const current = register("stale", "after-reset", fresh);
  assert.equal(current.id, old.id);
  evictMotionElement(old, "stale");
  register("other-after-reset", "after-reset", fresh);
  assert.deepEqual(pairs(), [["stale", "other-after-reset"]], "previous scene cleared a reused numeric ID");
}

// Foundation Web bridge must route every new provider action and expose eight app slots.
const foundationBridge = fs.readFileSync("platforms/web/cavetto-foundation.js", "utf8");
if (!foundationBridge.includes('const APPS = ["shell", "feed-reader", "staging-board", "file-manager", "home", "images", "books", "video"];')) {
  throw Error("Foundation Web bridge app list drifted");
}
for (const action of [
  "home_add", "home_edit", "home_reset",
  "images_import", "images_select", "images_edit", "images_tag", "images_add_tag", "images_export", "images_remove",
  "books_import", "books_select", "books_page", "books_bookmark", "books_excerpt", "books_export", "books_remove",
  "video_import", "video_select", "video_play", "video_pause", "video_seek", "video_next", "video_previous", "video_subtitle", "video_remove",
]) {
  if (!foundationBridge.includes(`"${action}"`)) throw Error(`Foundation Web bridge missing action ${action}`);
}

// Solid 2.0 semantic & matched-step protocol verification when bundle is built
if(fs.existsSync("dist/solid.js")){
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
  const res = await runBundle("dist/solid.js");
  if (!normalizeScene(res.scene)) {
    throw Error("solid normalized scene missing");
  }
  if (res.matchedBatches.length !== 4) {
    throw Error(`solid: expected 4 matched batches, got ${res.matchedBatches.length}`);
  }
  for (let i = 0; i < 4; i++) {
    if (res.matchedBatches[i].length !== 3) {
      throw Error(`solid matched batch ${i} op count mismatch: ${res.matchedBatches[i].length}`);
    }
    const types = res.matchedBatches[i].map((op) => op[0]).sort().join(",");
    if (types !== "attr,text,text") {
      throw Error(`solid matched op types mismatch: ${types}`);
    }
  }
}
console.log("CAVETTO_MUTATION_PROTOCOL_OK");
