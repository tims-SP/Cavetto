import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {setImmediate} from "node:timers/promises";
import vm from "node:vm";

const source = await readFile(new URL("../../platforms/web/site/start.js", import.meta.url), "utf8");
export class Worker extends EventTarget {
  constructor(state) { super(); this.state = state; }
  change(state) { this.state = state; this.dispatchEvent(new Event("statechange")); }
}
class Element extends EventTarget {
  textContent = "";
  attrs = new Set(["hidden"]);
  hasAttribute(name) { return this.attrs.has(name); }
  setAttribute(name) { this.attrs.add(name); }
  removeAttribute(name) { this.attrs.delete(name); }
}
export async function settle() { for(let i=0;i<4;i++) await setImmediate(); }
export async function boot(options={}) {
  const events=[], timers=new Map(), elements=new Map();
  const startup = new Element();
  startup.removeAttribute("hidden");
  elements.set("#startup", startup);
  const registration = new EventTarget();
  Object.assign(registration, {active:options.active ?? null, installing:options.installing ?? null, waiting:options.waiting ?? null});
  const window = new EventTarget();
  let timerId=0, released=false;
  const navigator={locks:{request:async(_name,_options,run)=>{try {await run({});} finally {released=true;}}},storage:{getDirectory(){}}};
  Object.assign(navigator, options.navigator);
  if(!options.missingServiceWorker) navigator.serviceWorker={
    controller:null,
    async register() {
      events.push("register");
      if (options.registrationFails) throw Error("offline install failed");
      if (options.registrationNever) return new Promise(()=>{});
      await options.registrationDelay;
      return registration;
    }
  };
  const identity={};
  const context=vm.createContext({
    console, HTMLElement:Element, navigator, window, AbortController, self:identity, top:identity,
    Worker, AbortSignal, ...options.globals,
    isSecureContext:true, crossOriginIsolated:options.isolated ?? true, SharedArrayBuffer, indexedDB:options.indexedDB,
    WebAssembly:{compileStreaming(){}},location:{reload(){events.push("reload");}},
    document:{querySelector(selector){if(!elements.has(selector))elements.set(selector,new Element());return elements.get(selector);}},
    setTimeout(run,delay){const id=++timerId;timers.set(id,{run,delay});return id;},
    clearTimeout(id){timers.delete(id);}
  });
  if (options.noIsolationProperty) delete context.crossOriginIsolated;
  const application=new vm.SyntheticModule(["launch"],function(){
    this.setExport("launch", async (warn, fail) => {
      events.push("launch");
      options.onLaunch?.({warn, fail});
      await options.launch;
    });
  },{context});
  await application.link(()=>{});await application.evaluate();
  const entry=new vm.SourceTextModule(source,{context,identifier:"start.js",
    importModuleDynamically:async specifier=>{assert.equal(specifier,"./application.js");await options.load;return application;}});
  await entry.link(()=>{throw Error("unexpected static dependency");});await entry.evaluate();await settle();
  return {events,timers,elements,registration,window,get released(){return released;},async advance(worker,state){
    if(state==="activating"||state==="activated")registration.active=worker;
    if(state==="activated")registration.installing=null;
    worker.change(state);await settle();
  },async expire(){for(const [id,{run}] of [...timers]){timers.delete(id);run();}await settle();}};
}

// Preview has a separate entry point that must work before any bindings load.
const preview = await readFile(new URL("../../platforms/web/cavetto-web-runtime.html", import.meta.url), "utf8");
const loader = preview.match(/<script type="module">([\s\S]*?)<\/script>/)[1];
export async function openPreview({load, launch} = {}) {
  const events = [], errors = [], timers = new Map(), elements = new Map();
  const window = new EventTarget();
  function element(id) {
    if (!elements.has(id)) elements.set(id, new Element());
    return elements.get(id);
  }
  const panel = element("cavetto-startup"), retry = new Element();
  const hud = element("cavetto-preview-hud");
  hud.inert = true;
  panel.hidden = false;
  panel.querySelector = selector => { assert.equal(selector, "a"); return retry; };
  const context = vm.createContext({
    window, document: { getElementById: element }, console: { error(...args) { errors.push(args); } },
    location: { reload() { events.push("reload"); } },
    setTimeout(fn, ms) { timers.set(fn, ms); return fn; }, clearTimeout(fn) { timers.delete(fn); },
  });
  const runtime = new vm.SyntheticModule(["startPreview"], function() {
    this.setExport("startPreview", fail => { events.push("start"); return launch?.(fail); });
  }, {context});
  await runtime.link(() => {});
  await runtime.evaluate();
  const entry = new vm.SourceTextModule(loader, {context, importModuleDynamically: async specifier => {
    assert.equal(specifier, "/platforms/web/cavetto-web-runtime.js");
    await load;
    return runtime;
  }});
  await entry.link(() => { throw Error("unexpected static dependency"); });
  await entry.evaluate();
  await settle();
  return {
    window, events, timers, errors, retry, panel, hud,
    title: element("cavetto-startup-title"), status: element("cavetto-startup-status"),
    click() {
      // An uncancelled click follows the entry's native reload link.
      if (retry.dispatchEvent(new Event("click", {cancelable: true}))) events.push("reload");
    },
  };
}
