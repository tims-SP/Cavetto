import test from "node:test";
import assert from "node:assert/strict";
import {BuiltinAccess,builtinIdentity,readBuiltinAccess} from "../../platforms/web/cavetto-builtin-access.js";
const roles=["shell","feed-reader","staging-board","file-manager","books"];
const integrity="sha256-" + "A".repeat(43) + "=";
const bundle=(role,digit="a")=>({manifest:JSON.stringify({artifact_id:role+":release",artifact_digest:digit.repeat(64),build_profile:"release",artifact_format:"source_js"}),builtinIntegrity:integrity});
function harness(initial) {
 const context={trusted:true,scope:"home",identities:Object.fromEntries(roles.map(role=>[role,builtinIdentity(role,bundle(role))])),actors:Object.fromEntries(roles.map(role=>[role,{}]))};
 const data={value:initial,failRead:false,failWrite:false,beforeWrite:undefined,holdRead:undefined,writes:0};
 const store={async read(){if(data.failRead)throw Error("read failed");const value=structuredClone(data.value);if(data.holdRead){const hold=data.holdRead;data.holdRead=undefined;await hold;}return value;},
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
 assert.deepEqual(h.data.value,stored);assert.equal(h.model.projection().unreadable,true);assert.equal(h.model.allowed("books_collect"),false);
 await assert.rejects(h.model.check(token));await assert.rejects(h.model.capture("books_collect"));
 h.data.failWrite=false;await h.model.reload();assert.equal(h.model.allowed("books_collect"),true);await assert.rejects(h.model.check(token));
});
test("read failure retires authority until explicit successful reload",async()=>{
 const h=harness();await h.model.initialize();await h.allow("books_collect");const token=await h.model.capture("books_collect");
 h.data.failRead=true;await assert.rejects(h.model.check(token));assert.equal(h.model.projection().unreadable,true);
 h.data.failRead=false;await assert.rejects(h.model.capture("books_collect"));await h.model.reload();assert.equal(h.model.allowed("books_collect"),true);await assert.rejects(h.model.check(token));
});
test("an old review cannot retarget a new release or VM during an awaited write",async()=>{
 const h=harness();await h.model.initialize();const invoker=h.apps();await h.model.review("books_collect",invoker);const stored=structuredClone(h.data.value);
 h.context.identities.books=builtinIdentity("books",bundle("books","b"));await assert.rejects(h.model.confirm("books_collect",invoker));assert.deepEqual(h.data.value,stored);
 await h.model.review("books_collect",invoker);h.data.beforeWrite=()=>{h.context.actors.books={};};
 await assert.rejects(h.model.confirm("books_collect",invoker));assert.deepEqual(h.data.value,stored);assert.equal(h.model.projection().unreadable,true);
});
test("same code in a new VM invalidates in-flight handles without auto-binding a new code grant",async()=>{
 const h=harness();await h.model.initialize();await h.allow("books_collect");const token=await h.model.capture("books_collect");
 h.context.actors.books={};await assert.rejects(h.model.check(token));assert.equal(h.model.allowed("books_collect"),true);
 h.context.identities.books=builtinIdentity("books",bundle("books","c"));assert.equal(h.model.allowed("books_collect"),false);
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
test("unrelated revoke preserves a pending source read and its token",async()=>{
 const h=harness();await h.model.initialize();await h.allow("books_collect");
 const release=holdRead(h),pending=h.model.capture("books_collect");await h.model.revoke("collect",h.apps());release();
 const token=await pending;assert.equal(await h.model.check(token),true);assert.equal(h.model.allowed("collect"),false);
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
