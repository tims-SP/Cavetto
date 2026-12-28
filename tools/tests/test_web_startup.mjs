import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {setImmediate} from "node:timers/promises";
import test from "node:test";
import vm from "node:vm";

const source = await readFile(new URL("../../platforms/web/site/start.js", import.meta.url), "utf8");
class Worker extends EventTarget {
  constructor(state) { super(); this.state = state; }
  change(state) { this.state = state; this.dispatchEvent(new Event("statechange")); }
}
class Element extends EventTarget {
  textContent = "";
  attrs = new Set(["hidden"]);
  setAttribute(name) { this.attrs.add(name); }
  removeAttribute(name) { this.attrs.delete(name); }
}
async function settle() { for(let i=0;i<4;i++) await setImmediate(); }
async function boot(options={}) {
  const events=[], timers=new Map(), elements=new Map();
  const registration = new EventTarget();
  Object.assign(registration, {active:options.active ?? null, installing:options.installing ?? null, waiting:options.waiting ?? null});
  const window = new EventTarget();
  let timerId=0, released=false;
  const navigator={locks:{request:async(_name,_options,run)=>{try {await run({});} finally {released=true;}}},storage:{getDirectory(){}}};
  if(!options.missingServiceWorker) navigator.serviceWorker={
    controller:null,
    async register() {events.push("register"); if(options.registrationFails) throw Error("offline install failed"); if(options.registrationNever) return new Promise(()=>{}); return registration;}
  };
  const identity={};
  const context=vm.createContext({
    console, HTMLElement:Element, navigator, window, AbortController, self:identity, top:identity,
    isSecureContext:true,crossOriginIsolated:true,SharedArrayBuffer,
    WebAssembly:{compileStreaming(){}},location:{reload(){events.push("reload");}},
    document:{querySelector(selector){if(!elements.has(selector))elements.set(selector,new Element());return elements.get(selector);}},
    setTimeout(run,_delay){const id=++timerId;timers.set(id,run);return id;},
    clearTimeout(id){timers.delete(id);}
  });
  const application=new vm.SyntheticModule(["launch"],function(){
    this.setExport("launch",async()=>{events.push("launch");await options.launch;});
  },{context});
  await application.link(()=>{});await application.evaluate();
  const entry=new vm.SourceTextModule(source,{context,identifier:"start.js",
    importModuleDynamically:async specifier=>{assert.equal(specifier,"./application.js");await options.load;return application;}});
  await entry.link(()=>{throw Error("unexpected static dependency");});await entry.evaluate();await settle();
  return {events,timers,elements,registration,window,get released(){return released;},async advance(worker,state){
    if(state==="activating"||state==="activated")registration.active=worker;
    if(state==="activated")registration.installing=null;
    worker.change(state);await settle();
  },async expire(){for(const [id,run] of [...timers]){timers.delete(id);run();}await settle();}};
}
test("first install activates before starting workspace workers",async()=>{
  const worker=new Worker("installing"),state=await boot({installing:worker});
  assert.deepEqual(state.events,["register"]);
  await state.advance(worker,"activating");assert.ok(!state.events.includes("launch"));
  await state.advance(worker,"activated");assert.deepEqual(state.events,["register","launch"]);
  assert.equal(state.timers.size,0);
});
test("activated worker starts without waiting for a controller",async()=>{
  const state=await boot({active:new Worker("activated")});
  assert.deepEqual(state.events,["register","launch"]);assert.equal(state.timers.size,0);
});
test("failed activation warns and releases startup",async()=>{
  const worker=new Worker("installing"),state=await boot({installing:worker});
  await state.advance(worker,"redundant");
  assert.deepEqual(state.events,["register","launch"]);
  assert.match(state.elements.get("#notice span").textContent,/Offline use is unavailable/);
  assert.equal(state.timers.size,0);
});
test("stalled activation has a bounded online fallback",async()=>{
  const worker=new Worker("installing"),state=await boot({installing:worker});
  assert.ok(!state.events.includes("launch"));assert.equal(state.timers.size,1);
  await state.expire();assert.deepEqual(state.events,["register","launch"]);
  await state.advance(worker,"activated");assert.equal(state.events.filter(x=>x==="launch").length,1);
});
test("registration failure cannot permanently block workspace",async()=>{
  const state=await boot({registrationFails:true});
  assert.deepEqual(state.events,["register","launch"]);
  assert.match(state.elements.get("#notice span").textContent,/Offline use is unavailable/);
});
test("no service worker support still permits online startup",async()=>{
  const state=await boot({missingServiceWorker:true});
  assert.deepEqual(state.events,["launch"]);assert.equal(state.timers.size,0);
});
test("existing activated generation keeps waiting update untouched",async()=>{
  const state=await boot({active:new Worker("activated"),waiting:new Worker("installed")});
  assert.deepEqual(state.events,["register","launch"]);
  assert.match(state.elements.get("#notice span").textContent,/Update ready/);
  assert.equal(state.registration.waiting.state,"installed");
});
test("registration with no usable worker falls back without waiting",async()=>{
  const state=await boot();assert.deepEqual(state.events,["register","launch"]);
  assert.equal(state.timers.size,0);
});

test("stalled registration also has a bounded fallback",async()=>{
  const state=await boot({registrationNever:true});
  assert.deepEqual(state.events,["register"]);assert.equal(state.timers.size,1);
  await state.expire();assert.deepEqual(state.events,["register","launch"]);
});

for (const phase of ["registration", "activation", "import", "launch"]) {
  test(`pagehide during ${phase} retires the workspace and releases its lock`,async()=>{
    const pending=Promise.withResolvers(), worker=new Worker("installing");
    const state=await boot({
      registrationNever:phase==="registration", installing:worker,
      active:phase==="activation"?null:new Worker("activated"),
      load:phase==="import"?pending.promise:undefined, launch:phase==="launch"?pending.promise:undefined,
    });
    const before=phase==="launch"?["register","launch"]:["register"];
    assert.deepEqual(state.events,before);
    assert.equal(state.released,false);
    state.window.dispatchEvent(new Event("pagehide"));
    await settle();
    // Do not admit another writer until an in-flight launch has settled.
    if(phase==="launch") assert.equal(state.released,false);
    pending.resolve();
    if(phase==="activation") await state.advance(worker,"activated");
    await settle();
    assert.deepEqual(state.events,before);
    assert.equal(state.released,true);
    assert.equal(state.timers.size,0);
  });
}

test("a superseded installation cannot overwrite a newer update notice",async()=>{
  const old=new Worker("installing"), current=new Worker("installing");
  const state=await boot({active:new Worker("activated"),installing:old});
  state.registration.installing=current;
  state.registration.dispatchEvent(new Event("updatefound"));
  current.change("installed");
  assert.match(state.elements.get("#notice span").textContent,/Update ready/);
  old.change("redundant");
  assert.match(state.elements.get("#notice span").textContent,/Update ready/);
});
