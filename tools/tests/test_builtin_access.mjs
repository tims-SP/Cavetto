import test from "node:test";
import assert from "node:assert/strict";
import {BuiltinAccess,builtinIdentity,readBuiltinAccess,BoardEditing,BOARD_EDIT_ACCESS,BOARD_EDIT_SNAPSHOT,BOARD_EDITS} from "../../platforms/web/cavetto-builtin-access.js";
test("Board page rejection settles only the next save in the active edit session",async()=>{
 const binding="a".repeat(64)+"/"+"b".repeat(64);
 const source={id:"1".repeat(64),entry:{text:"Story"},vm:{},feedRevision:1,board:{version:2,entries:[]}};
 const rule={version:1,generation:1,binding};
 const model=new BoardEditing({
  read:async()=>rule,
  [BOARD_EDIT_SNAPSHOT]:async()=>({[BOARD_EDIT_ACCESS]:rule,"board.json":source.board}),
 },()=>binding,()=>source);
 await model.refresh();
 const {id,grant}=model.payload();
 await model.open({id,grant});
 const {document}=model.payload();
 const request={id,grant,session:document.session,request:1,revision:null,text:"Draft"};
 for(const change of [{id:"other"},{grant:"other"},{session:"other"},{request:2}]){
  model.rejectSave({...request,...change});
  assert.equal(document.result,undefined);
 }
 model.rejectSave(request);
 assert.deepEqual(document.result,{request:1,status:"failed"});
 await model.save({...request,request:2,revision:"changed"});
 model.rejectSave(request);
 assert.deepEqual(document.result,{request:2,status:"conflict"});
 model.rejectSave({...request,request:3});
 assert.deepEqual(document.result,{request:3,status:"conflict"});
 model.retire();
 model.rejectSave({...request,request:4});
 assert.equal(document.result.request,3);
});
for(const failure of ["initial read","other copy","same copy","new copy"]){
 test(`Board save distinguishes a retryable ${failure} failure from a changed draft`,async()=>{
  const binding="a".repeat(64)+"/"+"b".repeat(64);
  const source={id:"1".repeat(64),entry:{text:"Story"},vm:{},feedRevision:1,board:{version:2,entries:[]}};
  const rule={version:1,generation:1,binding};
  const copy=text=>({revision:crypto.randomUUID(),text});
  let stored=failure==="new copy"?undefined:{version:1,articles:{[source.id]:copy("Saved")}};
  let first=true,writes=0;
  const model=new BoardEditing({
   [BOARD_EDIT_SNAPSHOT]:async()=>({[BOARD_EDIT_ACCESS]:rule,[BOARD_EDITS]:stored,"board.json":source.board}),
   async read(key){
    if(key===BOARD_EDIT_ACCESS)return rule;
    assert.equal(key,BOARD_EDITS);
    if(first&&failure==="initial read"){first=false;throw Error("Busy");}
    return structuredClone(stored);
   },
   async compareAndStoreAuthorized(key,old,next,limit,guard){
    assert.equal(key,BOARD_EDITS);assert.deepEqual(old,stored);assert.ok(guard());
    if(first){
     first=false;
     const id=failure==="other copy"?"2".repeat(64):source.id;
     stored={version:1,articles:{...stored?.articles,[id]:copy("Concurrent")}};
     throw Error("Changed");
    }
    writes++;stored=next;
   },
  },()=>binding,()=>source);
  await model.refresh();
  const {id,grant}=model.payload();
  await model.open({id,grant});
  const {document}=model.payload(), {session,revision}=document;
  const request={id,grant,session,revision,text:"Draft"};
  const retry=failure==="initial read"||failure==="other copy";
  await model.save({...request,request:1});
  assert.deepEqual(document.result,{request:1,status:retry?"failed":"conflict"});
  assert.equal(writes,0);assert.equal(document.revision,revision);
  await model.save({...request,request:2});
  assert.deepEqual(document.result,{request:2,status:retry?"saved":"conflict"});
  assert.equal(writes,retry?1:0);
  assert.equal(stored.articles[id].text,retry?"Draft":"Concurrent");
  if(failure==="other copy")assert.equal(stored.articles["2".repeat(64)].text,"Concurrent");
 });
}
const roles=["shell","feed-reader","staging-board","file-manager","books"];
const integrity="sha256-" + "A".repeat(43) + "=";
const bundle=(role,digit="a")=>({manifest:JSON.stringify({artifact_id:role+":release",artifact_digest:digit.repeat(64),build_profile:"release",artifact_format:"source_js"}),builtinIntegrity:integrity});
function harness(initial,initialIntent) {
 const context={trusted:true,scope:"home",identities:Object.fromEntries(roles.map(role=>[role,builtinIdentity(role,bundle(role))])),actors:Object.fromEntries(roles.map(role=>[role,{}]))};
 const data={intent:initialIntent,failIntent:false,value:initial,failRead:false,failWrite:false,beforeWrite:undefined,holdRead:undefined,writes:0};
 const store={async readDenials(){if(data.holdIntent)await data.holdIntent;if(data.failRead)throw Error("intent read failed");return structuredClone(data.intent);},
 async writeDenial(cap,deny,guard){if(data.failIntent)throw Error("intent write failed");if(!guard())throw Error("intent scope changed");const entries=new Set(data.intent?.denied??[]);if(deny)entries.add(cap);else entries.delete(cap);data.intent={version:1,denied:[...entries]};},
 async read(){if(data.failRead)throw Error("read failed");const value=structuredClone(data.value);if(data.holdRead){const hold=data.holdRead;data.holdRead=undefined;await hold;}return value;},
  async transact(expected,next,guard){data.beforeWrite?.();if(data.failWrite)throw Error("write failed");
   if(JSON.stringify(data.value)!==JSON.stringify(expected))throw Error("conflict");if(guard()!==true)throw Error("scope changed");
   data.value=structuredClone(next);data.writes++;}};
 const model=new BuiltinAccess(store,()=>context);
 const apps=()=>{context.scope="apps";return context.actors.shell;};
 const allow=async cap=>{const invoker=apps();await model.review(cap,invoker);return model.confirm(cap,invoker);};
 return {context,data,model,apps,allow};
}
test("only verified-format static roles become identities",()=>{
 assert.ok(builtinIdentity("books",bundle("books")));
 assert.equal(builtinIdentity("org.example.notes",bundle("org.example.notes")),undefined);
 assert.equal(builtinIdentity("staging-board",bundle("books")),undefined);
 assert.equal(builtinIdentity("books",{...bundle("books"),installation:"signed-app-1"}),undefined);
 assert.equal(builtinIdentity("books",{manifest:bundle("books").manifest}),undefined);
 const bad=bundle("books");bad.manifest=bad.manifest.replace('"release"','"debug"');assert.equal(builtinIdentity("books",bad),undefined);
});
test("bootstrap preserves only old Reader/Files links and explicit Books review persists",async()=>{
 const h=harness();await h.model.initialize();assert.ok(h.model.allowed("collect")&&h.model.allowed("save"));assert.equal(h.model.allowed("books_collect"),false);
 assert.equal(h.data.writes,1);const original=structuredClone(h.data.value.rules);
 await assert.rejects(h.model.review("books_collect",h.context.actors.shell));
 const invoker=h.apps();await h.model.review("books_collect",invoker);assert.equal(h.model.allowed("books_collect"),false);assert.equal(h.data.writes,1);
 assert.equal(h.model.projection().links.find(link=>link.capability==="books_collect").confirming,true);
 await h.model.confirm("books_collect",invoker);assert.equal(h.model.allowed("books_collect"),true);
 assert.deepEqual(h.data.value.rules.collect,original.collect);assert.deepEqual(h.data.value.rules.save,original.save);
 const fresh=harness(h.data.value);await fresh.model.initialize();assert.equal(fresh.model.allowed("books_collect"),true);
});
test("source-specific revocation does not retire the unrelated source token",async()=>{
 const h=harness();await h.model.initialize();await h.allow("books_collect");
 const reader=await h.model.capture("collect"),books=await h.model.capture("books_collect");
 await h.model.revoke("collect",h.apps());await assert.rejects(h.model.check(reader));assert.equal(await h.model.check(books),true);
 await h.allow("collect");const nextReader=await h.model.capture("collect");await h.model.revoke("books_collect",h.apps());
 await assert.rejects(h.model.check(books));assert.equal(await h.model.check(nextReader),true);
 await h.allow("books_collect");await assert.rejects(h.model.check(books),"restoring the same pair cannot revive a retired token");
});
test("failed writes pause runtime authority without pretending persistent revocation succeeded",async()=>{
 const h=harness();await h.model.initialize();await h.allow("books_collect");const token=await h.model.capture("books_collect"),stored=structuredClone(h.data.value);
 h.data.failWrite=true;await assert.rejects(h.model.revoke("books_collect",h.apps()));
 assert.deepEqual(h.data.value,stored);assert.equal(h.model.projection().retryRevoke,"books_collect");assert.equal(h.model.allowed("books_collect"),false);
 await assert.rejects(h.model.check(token));await assert.rejects(h.model.capture("books_collect"));
 h.data.failWrite=false;await h.model.reload();assert.equal(h.model.allowed("books_collect"),false);
 const reopened=harness(structuredClone(h.data.value),structuredClone(h.data.intent));await reopened.model.initialize();assert.equal(reopened.model.allowed("books_collect"),false);assert.equal(reopened.model.projection().retryRevoke,"books_collect");
 await h.model.revoke("books_collect",h.apps());assert.equal(h.data.value.rules.books_collect.grant,null);assert.equal(h.model.projection().retryRevoke,undefined);await assert.rejects(h.model.check(token));
});
test("read failure retires authority until explicit successful reload",async()=>{
 const h=harness();await h.model.initialize();await h.allow("books_collect");const token=await h.model.capture("books_collect");
 h.data.failRead=true;await assert.rejects(h.model.check(token));assert.equal(h.model.projection().unreadable,true);
 h.data.failRead=false;await assert.rejects(h.model.capture("books_collect"));await h.model.reload();assert.equal(h.model.allowed("books_collect"),true);await assert.rejects(h.model.check(token));
});
test("a replacement Shell never inherits confirmation, even before a layout switch commits",async()=>{
 const h=harness();await h.model.initialize();
 const invoker=h.apps(),replacement={};
 const editor=new BoardEditing({read:async()=>undefined},
  ()=>"a".repeat(64)+"/"+"b".repeat(64),()=>undefined,actor=>actor===h.context.actors.shell);
 await editor.change("allow",invoker);
 await h.model.review("books_collect",invoker);
 for(const actor of [invoker,replacement,invoker]){
  assert.equal(editor.projection(actor).confirming,actor===invoker);
  assert.equal(h.model.projection(actor).links.find(link=>link.capability==="books_collect").confirming,actor===invoker);
 }
 h.context.actors.shell=replacement;
 assert.equal(editor.projection().confirming,false);
 assert.equal(h.model.projection().links.some(link=>link.confirming),false);
});
test("an old review cannot retarget a new release or VM during an awaited write",async()=>{
 const h=harness();await h.model.initialize();const invoker=h.apps();await h.model.review("books_collect",invoker);const stored=structuredClone(h.data.value);
 h.context.identities.books=builtinIdentity("books",bundle("books","b"));await assert.rejects(h.model.confirm("books_collect",invoker));assert.deepEqual(h.data.value,stored);
 await h.model.review("books_collect",invoker);h.data.beforeWrite=()=>{h.context.actors.books={};};
 await assert.rejects(h.model.confirm("books_collect",invoker));assert.deepEqual(h.data.value,stored);assert.equal(h.model.projection().unreadable,true);
});
test("same code in a new VM invalidates in-flight handles without auto-binding a new code grant",async()=>{
 const h=harness();await h.model.initialize();await h.allow("books_collect");const token=await h.model.capture("books_collect");
 const prior=h.context.actors.books;
 h.context.actors.books={};await assert.rejects(h.model.check(token));assert.equal(h.model.allowed("books_collect"),true);
 h.context.actors.books=prior;
 assert.equal(h.model.valid(token),false);
 assert.equal(h.model.valid(await h.model.capture("books_collect")),true);
 h.context.identities.books=builtinIdentity("books",bundle("books","c"));assert.equal(h.model.allowed("books_collect"),false);
});
test("a missing Board selection retires the edit session even if the same row returns",async()=>{
 const binding="a".repeat(64)+"/"+"b".repeat(64);
 const source={id:"1".repeat(64),entry:{text:"Story"},vm:{},feedRevision:1,board:{version:2,entries:[]}};
 let selected=source;
 const rule={version:1,generation:1,binding};
 const model=new BoardEditing({
  read:async()=>rule,
  [BOARD_EDIT_SNAPSHOT]:async()=>({[BOARD_EDIT_ACCESS]:rule,"board.json":source.board}),
 },()=>binding,()=>selected);
 await model.refresh();
 const {id,grant}=model.payload();
 await model.open({id,grant});
 const {document}=model.payload();
 selected=undefined;
 assert.equal(model.payload(),undefined);
 selected=source;
 assert.equal(model.claimSave({id,grant,session:document.session,request:1}),undefined);
 const fresh=model.payload();
 assert.notEqual(fresh.grant,grant);
 assert.equal(fresh.document,undefined);
});
test("corrupt future or misbound policies never fall back to default grants",async()=>{
 const h=harness();await h.model.initialize();const value=structuredClone(h.data.value);
 for(const broken of [null,{...value,version:2},{...value,extra:true},{version:1,rules:{}},
  {...value,rules:{...value.rules,books_collect:{generation:0,grant:{caller:value.rules.collect.grant.caller,provider:value.rules.collect.grant.provider}}}}]){
  assert.throws(()=>readBuiltinAccess(broken));const isolated=harness(broken);await assert.rejects(isolated.model.initialize());assert.equal(isolated.data.writes,0);assert.equal(isolated.model.allowed("collect"),false);
 }
});
test("two roles cannot borrow one VM and cancelled review does not grant",async()=>{
 const h=harness();await h.model.initialize();h.context.actors.books=h.context.actors["staging-board"];assert.equal(h.model.binding("books_collect"),undefined);
 h.context.actors.books={};const invoker=h.apps();await h.model.review("books_collect",invoker);h.model.cancel();await assert.rejects(h.model.confirm("books_collect",invoker));assert.equal(h.model.allowed("books_collect"),false);
});

test("cancel during guarded publication cannot commit an old confirmation",async()=>{
 const h=harness();await h.model.initialize();const invoker=h.apps();await h.model.review("books_collect",invoker);const stored=structuredClone(h.data.value);
 h.data.beforeWrite=()=>h.model.cancel();await assert.rejects(h.model.confirm("books_collect",invoker));assert.deepEqual(h.data.value,stored);
});

function holdRead(h) {let release;h.data.holdRead=new Promise(resolve=>release=resolve);return release;}
test("late allowed read cannot revive a committed revoke or mint a lease",async()=>{
 const h=harness();await h.model.initialize();await h.allow("books_collect");
 const release=holdRead(h), pending=h.model.capture("books_collect");const rejected=assert.rejects(pending);
 await h.model.revoke("books_collect",h.apps());assert.equal(h.data.value.rules.books_collect.grant,null);
 release();await rejected;assert.equal(h.model.allowed("books_collect"),false);
});
test("late denied read cannot overwrite a confirmed grant",async()=>{
 const h=harness();await h.model.initialize();const release=holdRead(h),pending=h.model.capture("books_collect");const rejected=assert.rejects(pending);
 await h.allow("books_collect");release();await rejected;assert.equal(h.model.allowed("books_collect"),true);
 assert.ok(await h.model.capture("books_collect"));
});
test("reload and close invalidate pending capture reads",async()=>{
 for(const action of ["reload","close"]){
  const h=harness();await h.model.initialize();await h.allow("books_collect");
  const release=holdRead(h),pending=h.model.capture("books_collect"),rejected=assert.rejects(pending);
  await h.model[action]();release();await rejected;
  assert.equal(h.model.allowed("books_collect"),action==="reload");
 }
});
test("a pending connection revoke keeps its own intent and retry across stale controls",async()=>{
 for(const action of ["review","confirm","revoke"]){
  const h=harness();await h.model.initialize();
  const invoker=h.apps();
  await h.model.review("books_collect",invoker);
  const write=h.model.store.writeDenial;
  let release;
  const gate=new Promise(resolve=>{release=resolve;});
  h.model.store.writeDenial=async(cap,...args)=>{
   if(cap==="save")await gate;
   return write(cap,...args);
  };
  const revoke=h.model.revoke("save",invoker);
  const [other]=await Promise.allSettled([h.model[action]("books_collect",invoker)]);
  h.data.failWrite=true;release();
  const [first]=await Promise.allSettled([revoke]);
  assert.equal(other.status,"rejected",action);
  assert.equal(first.status,"rejected",action);
  assert.match(first.reason.message,/write failed/,action);
  assert.deepEqual(h.data.intent.denied,["save"]);
  assert.equal(h.model.projection().retryRevoke,"save");
  h.data.failWrite=false;await h.model.revoke("save",invoker);
  assert.equal(h.model.projection().retryRevoke,undefined);
  assert.equal(h.model.allowed("save"),false);
  assert.equal(h.model.allowed("collect"),true);
 }
});

test("a partly stale read can update one rule without rewriting the last committed policy",async()=>{
 const h=harness();await h.model.initialize();
 const before=structuredClone(h.data.value);
 h.data.value.rules.save={generation:1,grant:null};
 const release=holdRead(h),reading=h.model.capture("save");
 h.data.value=before;
 const write=h.model.store.transact;
 let published;
 h.model.store.transact=async(expected,next,guard)=>{
  await write(expected,next,guard);published=next;
 };
 await h.model.revoke("collect",h.apps());
 const committed=structuredClone(published);
 release();await assert.rejects(reading);
 assert.equal(h.model.allowed("save"),false);
 assert.equal(h.model.allowed("collect"),false);
 assert.deepEqual(published,committed);
 assert.deepEqual(h.data.value,committed);
});

test("unrelated revoke preserves a pending source read and its token",async()=>{
 const h=harness();await h.model.initialize();await h.allow("books_collect");
 const release=holdRead(h),pending=h.model.capture("books_collect");await h.model.revoke("collect",h.apps());release();
 const token=await pending;assert.equal(await h.model.check(token),true);assert.equal(h.model.allowed("collect"),false);
});

test("retry refuses a regressed, rewritten or missing policy until current data returns",async()=>{
 const h=harness();await h.model.initialize();
 const older=structuredClone(h.data.value);
 await h.model.revoke("save",h.apps());
 await h.allow("save");
 const current=structuredClone(h.data.value);
 const rewritten=structuredClone(current);rewritten.rules.save.grant=null;
 for(const invalid of [older,rewritten,undefined]){
  h.data.value=invalid;
  await assert.rejects(h.model.reload());
  assert.equal(h.model.allowed("save"),false);
  assert.equal(h.model.projection().unreadable,true);
  h.data.value=current;
  await h.model.reload();
  assert.equal(h.model.allowed("save"),true);
 }
});
test("Apps can revoke a saved grant without a live matching release", async () => {
  for (const [capability, role] of [["save", "file-manager"], ["books_collect", "books"]]) {
    const h = harness();
    await h.model.initialize();
    if (!h.model.allowed(capability)) await h.allow(capability);
    const actor = h.apps();
    const link = invoker => h.model.projection(invoker).links.find(row => row.capability === capability);
    assert.ok(!link(actor).revokeSaved);
    h.context.identities[role] = builtinIdentity(role, bundle(role, "c"));
    assert.ok(link(actor).available && !link(actor).allowed && link(actor).revokeSaved);
    assert.ok(!link({}).revokeSaved);
    await h.model.review(capability, actor);
    assert.ok(link(actor).confirming && !link(actor).revokeSaved);
    h.model.cancel();
    delete h.context.actors[role];
    assert.ok(h.model.projection(actor).available && !link(actor).available && link(actor).revokeSaved);
    delete h.context.actors["staging-board"];
    const stopped = h.model.projection(actor);
    assert.ok(!stopped.available && !stopped.retryRevoke && link(actor).revokeSaved);
    assert.ok(!stopped.links.find(row => row.capability === "collect").revokeSaved);
    await h.model.revoke(capability, actor);
    assert.ok(!link(actor).revokeSaved);
    const reopened = harness(h.data.value, h.data.intent);
    await reopened.model.initialize();
    assert.equal(reopened.model.allowed(capability), false);
    assert.equal(reopened.model.allowed("collect"), true);
  }
});

test("a stopped endpoint cannot prevent revocation or leave its old lease usable",async()=>{
 const h=harness();await h.model.initialize();
 const lease=await h.model.capture("save");
 const write=h.model.store.writeDenial;
 h.model.store.writeDenial=(...args)=>{
  delete h.context.actors["file-manager"];
  return write(...args);
 };
 await h.model.revoke("save",h.apps());
 assert.deepEqual(h.data.intent.denied,["save"]);
 assert.equal(h.data.value.rules.save.grant,null);
 assert.equal(h.model.valid(lease),false);
 const reopened=harness(h.data.value,h.data.intent);await reopened.model.initialize();
 assert.equal(reopened.model.allowed("save"),false);
 assert.equal(reopened.model.allowed("collect"),true);
});

test("Apps can finish a pending revocation after a built-in release changes",async()=>{
 for(const [capability,role] of [["save","file-manager"],["books_collect","books"]]){
  const h=harness();await h.model.initialize();
  if(!h.model.allowed(capability))await h.allow(capability);
  h.data.failWrite=true;
  await assert.rejects(h.model.revoke(capability,h.apps()),/write failed/);
  const retry=harness(h.data.value,h.data.intent);
  retry.context.identities[role]=builtinIdentity(role,bundle(role,"c"));
  await retry.model.initialize();
  assert.equal(retry.model.projection().retryRevoke,capability);
  assert.equal(retry.model.allowed(capability),false);
  await retry.model.revoke(capability,retry.apps());
  assert.equal(retry.data.value.rules[capability].grant,null);
  assert.deepEqual(retry.data.intent.denied,[capability]);
  assert.equal(retry.model.projection().retryRevoke,undefined);
  assert.equal(retry.model.allowed("collect"),true);
  const reverted=harness(retry.data.value,retry.data.intent);await reverted.model.initialize();
  assert.equal(reverted.model.allowed(capability),false);
  await retry.allow(capability);
  assert.equal(retry.model.allowed(capability),true);
 }
});

test("restoring a connection rechecks both VMs before clearing a durable denial",async()=>{
 for(const role of ["staging-board","file-manager"]){
  const h=harness();await h.model.initialize();
  await h.model.revoke("save",h.apps());
  const write=h.model.store.writeDenial;
  h.model.store.writeDenial=(...args)=>{h.context.actors[role]={};return write(...args);};
  await assert.rejects(h.allow("save"));
  assert.deepEqual(h.data.intent.denied,["save"]);
  assert.equal(h.model.allowed("save"),false);
  const reopened=harness(h.data.value,h.data.intent);await reopened.model.initialize();
  assert.equal(reopened.model.projection().retryRevoke,"save");
  assert.equal(reopened.model.allowed("save"),false);
 }
});
test("a retired confirmation cannot clear the denial of a new session",async()=>{
 const h=harness();await h.model.initialize();
 await h.model.revoke("save",h.apps());
 const write=h.model.store.writeDenial;
 h.model.store.writeDenial=async(...args)=>{await write(...args);await h.model.reload();};
 await assert.rejects(h.allow("save"));
 assert.equal(h.model.projection().retryRevoke,"save");
 assert.equal(h.model.allowed("save"),false);
 h.model.store.writeDenial=write;
 await h.model.revoke("save",h.apps());
 await h.allow("save");
 assert.equal(h.model.allowed("save"),true);
});
test("revoking one connection cannot resume another after a failed denial read",async()=>{
 const h=harness();
 await h.model.initialize();
 await h.allow("books_collect");
 h.data.intent={version:1,denied:["save"]};
 const read=h.model.store.readDenials;
 h.model.store.readDenials=async()=>{throw Error("intent unavailable");};
 await assert.rejects(h.model.reload(),/intent unavailable/);
 assert.equal(h.model.allowed("save"),false);
 h.model.store.readDenials=read;
 await h.model.revoke("books_collect",h.apps());
 assert.equal(h.model.allowed("save"),false);
 assert.equal(h.model.projection().retryRevoke,"save");
 assert.equal(h.data.value.rules.books_collect.grant,null);
 await h.model.revoke("save",h.apps());
 assert.equal(h.model.projection().retryRevoke,undefined);
 assert.equal(h.model.allowed("save"),false);
 assert.equal(h.model.allowed("collect"),true);
});

test("a committed Board revoke cannot offer edits while the updated rule is being read",async()=>{
 const binding="a".repeat(64)+"/"+"b".repeat(64),invoker={};
 const source={id:"2".repeat(64),entry:{text:"Article"},vm:{},feedRevision:1,board:{version:2,entries:[]}};
 let rule={version:1,generation:1,binding};
 const previous=structuredClone(rule);
 let resume,entered;
 const reading=new Promise(resolve=>{entered=resolve;});
 const wait=new Promise(resolve=>{resume=resolve;});
 const model=new BoardEditing({
  async read(){
   if(rule.generation===1)return previous;
   entered();
   return wait;
  },
  async compareAndStore(key,current,next,limit,guard){
   assert.equal(key,BOARD_EDIT_ACCESS);
   assert.deepEqual(current,previous);
   assert.ok(guard());
   rule=next;
  }
 },()=>binding,()=>source,actor=>actor===invoker);
 await model.refresh();
 assert.ok(model.payload()?.grant);
 const pending=model.change("revoke",invoker);
 await reading;
 try{
  assert.equal(model.projection().allowed,false);
  assert.equal(model.payload(),undefined);
 }finally{
  resume(previous);
  await pending;
 }
 assert.equal(model.projection().allowed,false);
 assert.equal(model.payload(),undefined);
 model.library.read=async()=>rule;
 await model.refresh();
 assert.equal(model.projection().revokeFailed,false);
 assert.equal(model.projection().allowed,false);
});

test("Board revoke failure pauses this session until the saved grant is explicitly retired",async()=>{
 const binding="a".repeat(64)+"/"+"b".repeat(64),invoker={};
 const source={id:"2".repeat(64),entry:{text:"Article"},vm:{},feedRevision:1,board:{version:2,entries:[]}};
 let rule={version:1,generation:1,binding},writes=0,unreadable=false;
 const storage={
  async read(){if(unreadable)throw Error("read failed");return structuredClone(rule);},
  async compareAndStore(key,previous,next,limit,guard){
   assert.equal(key,BOARD_EDIT_ACCESS);
   assert.deepEqual(previous,rule);
   assert.equal(guard(),true);
   if (++writes===1) throw Error("storage unavailable");
   if (writes===2) {
    await assert.rejects(model.change("allow",invoker),/unavailable/);
    assert.ok(guard(),"a stale request cannot cancel the pending revoke");
   }
   rule=structuredClone(next);
  },
 };
 const create=()=>new BoardEditing(storage,()=>binding,()=>source,actor=>actor===invoker);
 const model=create();
 await model.refresh();
 const first=model.payload();
 assert.ok(first.grant);
 await assert.rejects(model.change("revoke",invoker),/storage unavailable/);
 for (const action of ["allow","confirm"]) {
  await assert.rejects(model.change(action,invoker),/unavailable|expired/);
  assert.equal(model.projection().confirming,false);
  assert.equal(model.projection().revokeFailed,true);
  assert.equal(writes,1);
  assert.equal(model.payload(),undefined);
 }
 for(const refresh of [false,true]){
  if(refresh) await model.refresh();
  const link=model.projection();
  assert.equal(link.allowed,false);
  assert.equal(link.revokeFailed,true);
  assert.equal(link.confirming,false);
  assert.equal(model.payload(),undefined);
  assert.equal(writes,1);
 }
 const original=rule;
 for (const generation of [0,original.generation]) {
  rule={version:1,generation,binding:null};
  await model.refresh();
  assert.equal(model.projection().available,false);
  assert.equal(model.projection().revokeFailed,true);
  assert.equal(model.payload(),undefined);
 }
 rule=original;
 unreadable=true;
 await model.refresh();
 assert.equal(model.projection().available,false);
 assert.equal(model.projection().allowed,false);
 assert.equal(model.projection().revokeFailed,true);
 await assert.rejects(model.change("revoke",invoker),/unavailable/);
 assert.equal(writes,1);
 assert.equal(model.projection().revokeFailed,true);
 assert.equal(model.payload(),undefined);
 unreadable=false;
 const reopened=create();
 await reopened.refresh();
 assert.equal(reopened.projection().allowed,true,"a failed write did not persist a denial");
 await model.change("revoke",invoker);
 assert.deepEqual(rule,{version:1,generation:2,binding:null});
 assert.ok(!model.projection().revokeFailed);
 assert.equal(model.payload(),undefined);
 await model.change("allow",invoker);
 assert.equal(model.payload(),undefined);
 await model.change("confirm",invoker);
 assert.equal(rule.generation,3);
 assert.notEqual(model.payload().grant,first.grant);
 // The stored rule may now belong to a different release. Do not erase it on retry.
 rule={version:1,generation:4,binding:"c".repeat(64)+"/"+"d".repeat(64)};
 await model.change("revoke",invoker);
 assert.equal(writes,3);
 assert.equal(rule.generation,4);
 assert.ok(!model.projection().revokeFailed);
 assert.equal(model.projection().allowed,false);
});
for (const after of ["stopped","replaced"]) {
 test(`Board can finish a pending revocation after the endpoint is ${after}`,async()=>{
  const binding="a".repeat(64)+"/"+"b".repeat(64),invoker={};
  let live=binding,rule={version:1,generation:3,binding},writes=0;
  const store={
   async read(){return structuredClone(rule);},
   async compareAndStore(key,previous,next,limit,guard){
    assert.equal(key,BOARD_EDIT_ACCESS);assert.deepEqual(previous,rule);
    assert.ok(guard());
    if(++writes===1)throw Error("save interrupted");
    rule=structuredClone(next);
   }
  };
  const create=()=>new BoardEditing(store,()=>live,()=>undefined,actor=>actor===invoker);
  const model=create();await model.refresh();
  const unavailable=after==="stopped"?undefined:"c".repeat(64)+"/"+"d".repeat(64);
  live=unavailable;
  assert.ok(model.projection(invoker).revokeSaved);
  assert.ok(!model.projection({}).revokeSaved);
  live=binding;
  await assert.rejects(model.change("revoke",invoker),/save interrupted/);
  live=unavailable;
  await model.refresh();
  assert.equal(model.projection().revokeFailed,true);
  assert.ok(!model.projection(invoker).revokeSaved);
  await assert.rejects(model.change("allow",invoker),/unavailable/);
  await assert.rejects(model.change("revoke",{}),/unavailable/);
  assert.equal(writes,1);
  await model.change("revoke",invoker);
  assert.equal(model.projection().revokeFailed,false);
  assert.deepEqual(rule,{version:1,generation:4,binding:null});
  live=binding;
  const reopened=create();await reopened.refresh();
  assert.equal(reopened.projection().allowed,false);
 });
}

test("a stale Board revoke cannot clear a grant replaced during readback",async()=>{
 const binding="a".repeat(64)+"/"+"b".repeat(64),invoker={};
 let rule={version:1,generation:2,binding},writes=0;
 const model=new BoardEditing({
  async read(){return structuredClone(rule);},
  async compareAndStore(){writes++;}
 },()=>binding,()=>undefined,actor=>actor===invoker);
 await model.refresh();
 assert.equal(model.projection().allowed,true);
 rule={version:1,generation:3,binding};
 await model.change("revoke",invoker);
 assert.equal(writes,0);
 assert.equal(model.projection().revokeFailed,false);
 assert.equal(model.projection().allowed,false);
});

for (const observed of ["denial","replacement"]) {
 test(`Board handles a stale revoke when the next rule observed is a ${observed}`,async()=>{
  const binding="a".repeat(64)+"/"+"b".repeat(64),first={},second={};
  const source={id:"2".repeat(64),entry:{text:"Article"},vm:{},feedRevision:1,board:{version:2,entries:[]}};
  let rule={version:1,generation:1,binding};
  const writes=[];
  const store={
   async read(){return structuredClone(rule);},
   async [BOARD_EDIT_SNAPSHOT](){return {[BOARD_EDIT_ACCESS]:structuredClone(rule),"board.json":source.board};},
   async compareAndStore(key,previous,next,limit,guard){
    assert.equal(key,BOARD_EDIT_ACCESS);
    assert.deepEqual(previous,rule);
    assert.ok(guard());
    writes.push(next.binding);
    rule=structuredClone(next);
   },
  };
  const create=shell=>new BoardEditing(store,()=>binding,()=>source,actor=>actor===shell);
  const local=create(first),other=create(second);
  await local.refresh();
  const old=local.payload();
  await local.open(old);
  const draft=local.payload().document;
  await other.refresh();
  await other.change("revoke",second);
  if (observed==="denial") {
   await local.change("revoke",first);
   assert.equal(local.payload(),undefined);
   assert.equal(local.projection(first).revokeSaved,false);
  }
  await other.change("allow",second);
  await other.change("confirm",second);
  if (observed==="replacement") await local.change("revoke",first);
  await local.refresh();
  assert.deepEqual(writes,[null,binding],"the stale revoke must not overwrite either newer decision");
  assert.equal(local.projection(first).revokeFailed,false);
  if (observed==="denial") {
   assert.equal(local.projection(first).allowed,true);
   const current=local.payload();
   assert.notEqual(current.grant,old.grant);
   assert.equal(current.document,undefined);
   await assert.rejects(local.open(old),/expired/);
   await local.open(current);
   assert.notEqual(local.payload().document.session,draft.session);
  } else {
   assert.equal(local.payload(),undefined);
   assert.equal(local.projection(first).allowed,false);
   assert.equal(local.projection(second).revokeSaved,false);
   assert.equal(local.projection(first).revokeSaved,true);
   await local.change("allow",first);
   assert.equal(local.projection(first).revokeSaved,false);
   local.cancel();
   assert.equal(local.projection(first).revokeSaved,true);
   await local.change("revoke",first);
   assert.deepEqual(writes,[null,binding,null]);
   assert.equal(local.payload(),undefined);
   assert.equal(local.projection(first).revokeSaved,false);
  }
 });
}

test("Board editing resumes after a committed revoke with transient readback failure and a fresh review",async()=>{
 const binding="a".repeat(64)+"/"+"b".repeat(64),invoker={};
 const source={id:"2".repeat(64),entry:{text:"Article"},vm:{},feedRevision:1,board:{version:2,entries:[]}};
 let rule={version:1,generation:1,binding},unreadable=false;
 const storage={
  async read(){
   if(unreadable){unreadable=false;throw Error("read interrupted");}
   return structuredClone(rule);
  },
  async compareAndStore(key,previous,next,limit,guard){
   assert.ok(guard());assert.deepEqual(previous,rule);
   rule=structuredClone(next);unreadable=next.binding===null;
  }
 };
 const create=()=>new BoardEditing(storage,()=>binding,()=>source,actor=>actor===invoker);
 const model=create();await model.refresh();
 const initial=model.payload().grant;
 await model.change("revoke",invoker);
 assert.equal(model.projection().available,false);
 assert.equal(model.payload(),undefined);
 await model.refresh();
 assert.equal(model.projection().available,true);
 assert.equal(model.projection().allowed,false);
 await model.change("allow",invoker);
 assert.ok(model.projection().confirming);
 assert.equal(model.payload(),undefined);
 await model.change("confirm",invoker);
 await model.refresh();
 assert.deepEqual(rule,{version:1,generation:3,binding});
 const reopened=create();await reopened.refresh();
 assert.equal(model.projection().allowed,true);
 assert.equal(model.projection().revokeFailed,false);
 assert.deepEqual(model.projection(),reopened.projection());
 assert.notEqual(model.payload().grant,initial);
});

test("cancelling Board edit review retires an outstanding read and a guarded write",async()=>{
 const binding="a".repeat(64)+"/"+"b".repeat(64),invoker={};
 let writes=0;
 const model=new BoardEditing({
  async read(){return undefined;},
  async compareAndStore(key,previous,next,limit,guard){
   model.cancel();
   if(!guard())throw Error("retired");
   writes++;
  }
 },()=>binding,()=>undefined,actor=>actor===invoker);
 const pending=model.change("allow",invoker);
 model.cancel();
 await assert.rejects(pending);
 assert.equal(model.projection().confirming,false);
 await model.change("allow",invoker);
 assert.equal(model.projection().confirming,true);
 await assert.rejects(model.change("confirm",invoker),/retired/);
 assert.equal(writes,0);
});
for(const phase of ["policy","intent"]){
 for(const change of ["cancel","leave","replace","release"]){
  test(`Apps retry retires on ${change} during ${phase} read`,async()=>{
   const h=harness();await h.model.initialize();h.apps();
   const token=await h.model.capture("save");
   let resume,entered;
   const waiting=new Promise(resolve=>{entered=resolve;});
   const held=new Promise(resolve=>{resume=resolve;});
   const key=phase==="policy"?"read":"readDenials",read=h.model.store[key];
   h.model.store[key]=async()=>{const result=await read();entered();await held;return result;};
   const retry=h.model.reload();
   await waiting;
   if(change==="cancel")h.model.cancel();
   if(change==="leave")h.context.scope="home";
   if(change==="replace")h.context.actors.shell={};
   if(change==="release")h.context.identities.shell=builtinIdentity("shell",bundle("shell","b"));
   resume();
   await assert.rejects(retry,/superseded/);
   assert.equal(h.model.projection().unreadable,true);
   assert.equal(h.model.allowed("save"),false);
   h.apps();await h.model.reload();
   assert.equal(h.model.allowed("save"),true);
   assert.equal(h.model.valid(token),false);
   assert.equal(h.data.writes,1);
  });
 }
}
test("a retry outside Apps cannot interrupt a current connection",async()=>{
 const h=harness();await h.model.initialize();
 const lease=await h.model.capture("save");
 await assert.rejects(h.model.reload());
 assert.equal(h.model.valid(lease),true);
});
test("Board rejects stale or unknown changes before invalidating a review or an editing session",async()=>{
 const binding="a".repeat(64)+"/"+"b".repeat(64),invoker={};
 let writes=0;
 const model=new BoardEditing({
  async read(){return {version:1,binding,generation:2};},
  async compareAndStore(){writes++;},
 },()=>binding,()=>undefined,actor=>actor===invoker);
 await model.change("allow",invoker);
 for(const [operation,actor] of [["revoke",{}],["other",invoker]]){
  await assert.rejects(model.change(operation,actor));
  assert.equal(model.projection().allowed,true);
  assert.equal(model.projection().confirming,true);
  assert.equal(writes,0);
 }
});
test("an older reload cannot adopt authority after a committed revoke",async()=>{
 const h=harness();await h.model.initialize();await h.allow("books_collect");
 const release=holdRead(h),pending=h.model.reload(),rejected=assert.rejects(pending);
 await h.model.revoke("books_collect",h.apps());release();await rejected;
 assert.equal(h.data.value.rules.books_collect.grant,null);assert.equal(h.model.allowed("books_collect"),false);
 assert.equal(h.model.allowed("collect"),true);assert.equal(h.model.projection().unreadable,false);
});
test("Save release changes require explicit review and never revive old handles",async()=>{
 const h=harness();await h.model.initialize();await h.allow('books_collect');
 const saved=await h.model.capture('save'),books=await h.model.capture('books_collect');
 await h.model.revoke('save',h.apps());assert.equal(await h.model.check(books),true);await assert.rejects(h.model.check(saved));
 await h.allow('save');await assert.rejects(h.model.check(saved));
 const next=await h.model.capture('save');h.context.identities['file-manager']=builtinIdentity('file-manager',bundle('file-manager','d'));
 assert.equal(h.model.allowed('save'),false);await assert.rejects(h.model.check(next));
 await h.allow('save');assert.equal(h.model.allowed('save'),true);assert.equal(await h.model.check(books),true);
});

test("total storage failure preserves policy but exposes retry and restart risk without claiming durable denial",async()=>{
 const h=harness();await h.model.initialize();const saved=structuredClone(h.data.value);h.data.failWrite=true;h.data.failIntent=true;await assert.rejects(h.model.revoke("save",h.apps()));assert.deepEqual(h.data.value,saved);assert.equal(h.data.intent,undefined);assert.equal(h.model.projection().retryRevoke,"save");assert.equal(h.model.projection().retryAvailable,false);await h.model.reload();assert.equal(h.model.allowed("save"),false);
 const reopened=harness(saved);await reopened.model.initialize();assert.equal(reopened.model.allowed("save"),true,"all durable writes failed: reopening risk must not be represented as saved denial");
 h.data.failWrite=false;h.data.failIntent=false;await h.model.revoke("save",h.apps());assert.equal(h.data.value.rules.save.grant,null);
});
test("successful revocation intent requires a fresh explicit grant and cannot silently revive",async()=>{
 const h=harness();await h.model.initialize();await h.model.revoke("save",h.apps());const reopened=harness(h.data.value,h.data.intent);await reopened.model.initialize();assert.equal(reopened.model.allowed("save"),false);await reopened.allow("save");assert.equal(reopened.model.allowed("save"),true);assert.deepEqual(reopened.data.intent.denied,[]);
});

test("multiple durable denial intents remain retry-only until each policy denial is saved",async()=>{
 const old=harness();await old.model.initialize();const h=harness(old.data.value,{version:1,denied:["collect","save"]});await h.model.initialize();assert.equal(h.model.projection().retryRevoke,"collect");await h.model.revoke("collect",h.apps());assert.equal(h.model.projection().retryRevoke,"save");assert.equal(h.model.allowed("save"),false);await h.model.revoke("save",h.apps());assert.equal(h.model.projection().retryRevoke,undefined);assert.equal(h.model.allowed("collect"),false);assert.equal(h.model.allowed("save"),false);
});

test("old persisted grants remain blocked while denial intent is being read",async()=>{
 const old=harness();await old.model.initialize();const h=harness(old.data.value,{version:1,denied:["save"]});let release;h.data.holdIntent=new Promise(resolve=>release=resolve);const load=h.model.initialize();await new Promise(resolve=>setImmediate(resolve));assert.equal(h.model.allowed("save"),false);release();await load;assert.equal(h.model.allowed("save"),false);assert.equal(h.model.projection().retryRevoke,"save");
});
test("corrupt denial intent fails closed without rewriting the policy",async()=>{
 const old=harness();await old.model.initialize();const h=harness(old.data.value,{version:2,denied:["save"]});const before=structuredClone(h.data.value);await assert.rejects(h.model.initialize());assert.equal(h.model.allowed("save"),false);assert.deepEqual(h.data.value,before);
});
