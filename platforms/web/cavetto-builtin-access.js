// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/specs/runtime-and-core.md
// This is the static Web Host's built-in policy, not a signed SDK identity or
// WASI/Core permission receipt. Fetch SRI and VM source-digest verification must
// finish before the host supplies a bundle to builtinIdentity.
export const BUILTIN_ACCESS_KEY = "builtin-access.json";
export const BUILTIN_ACCESS_LIMIT = 8192;
export const BUILTIN_LINKS = Object.freeze({
  collect:Object.freeze(["feed-reader", "staging-board"]),
  save:Object.freeze(["staging-board", "file-manager"]),
  books_collect:Object.freeze(["books", "staging-board"]),
});
const capabilities = Object.keys(BUILTIN_LINKS);
const roles = new Set(["shell",...Object.values(BUILTIN_LINKS).flat()]);
const hex = value => typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
const sri = value => typeof value === "string" && /^sha256-[A-Za-z0-9+/]{43}=$/.test(value);
const object = value => value !== null && typeof value === "object" && !Array.isArray(value);
const fields = (value, keys) => object(value) && Object.keys(value).length === keys.length && keys.every(key => Object.hasOwn(value,key));
const same = (left,right) => JSON.stringify(left) === JSON.stringify(right);
const clone = value => JSON.parse(JSON.stringify(value));
function known(capability) {if (!Object.hasOwn(BUILTIN_LINKS,capability)) throw Error("Unknown built-in connection");}
function identity(role, value) {
  if (!roles.has(role)) throw Error("Unknown built-in role");
  const names = role === "shell" ? ["shell:release","shell-deck:release"] : [role + ":release"];
  if (!fields(value,["role","artifact","digest","integrity"]) || value.role !== role ||
    !names.includes(value.artifact) || !hex(value.digest) || !sri(value.integrity)) throw Error("Invalid built-in identity");
  return {role,artifact:value.artifact,digest:value.digest,integrity:value.integrity};
}
export function builtinIdentity(role, bundle) {
  try {
    if (!object(bundle) || bundle.installation != null || typeof bundle.manifest !== "string") return;
    const info = JSON.parse(bundle.manifest);
    if (info.build_profile !== "release" || info.artifact_format !== "source_js") return;
    return Object.freeze(identity(role,{role,artifact:info.artifact_id,digest:info.artifact_digest,integrity:bundle.builtinIntegrity}));
  } catch {return;}
}
function pair(capability, value) {
  known(capability);
  if (!fields(value,["caller","provider"])) throw Error("Invalid built-in endpoints");
  const [caller,provider] = BUILTIN_LINKS[capability];
  return {caller:identity(caller,value.caller),provider:identity(provider,value.provider)};
}
export function readBuiltinAccess(value) {
  if (!fields(value,["version","rules"]) || value.version !== 1 || !fields(value.rules,capabilities) ||
    JSON.stringify(value).length > BUILTIN_ACCESS_LIMIT) throw Error("Unreadable built-in access policy");
  const rules = {};
  for (const capability of capabilities) {
    const rule = value.rules[capability];
    if (!fields(rule,["generation","grant"]) || !Number.isSafeInteger(rule.generation) || rule.generation < 0) throw Error("Invalid built-in access generation");
    rules[capability] = {generation:rule.generation,grant:rule.grant === null ? null : pair(capability,rule.grant)};
  }
  return {version:1,rules};
}
function empty() {return {version:1,rules:Object.fromEntries(capabilities.map(cap => [cap,{generation:0,grant:null}]))};}

/** The store must run guard synchronously within the same CAS publication
 * transaction; an ordinary read followed by an unguarded write is insufficient.
 * context returns trusted live VM references and identities, never UI data.
 */
export class BuiltinAccess {
  constructor(store, context, wake = () => {}) {
    this.store=store;this.context=context;this.wake=wake;this.raw=undefined;this.doc=empty();
    this.paused=false;this.started=false;this.closed=false;this.pending=undefined;this.uiVersion=0;
    this.epochs=Object.fromEntries(capabilities.map(cap => [cap,0]));this.leases=new WeakSet();this.changing=new Set();
  }
  binding(capability, context = this.context()) {
    known(capability);
    if (context.trusted !== true) return;
    const [caller,provider]=BUILTIN_LINKS[capability];
    if (!context.actors?.[caller] || !context.actors?.[provider] || context.actors[caller] === context.actors[provider]) return;
    try {return {pair:pair(capability,{caller:context.identities?.[caller],provider:context.identities?.[provider]}),
      refs:[context.actors[caller],context.actors[provider]]};} catch {return;}
  }
  matchesBinding(capability, binding) {
    const current=this.binding(capability);
    return Boolean(current && same(current.pair,binding.pair) && current.refs.every((ref,index) => ref === binding.refs[index]));
  }
  ui(invoker, captured) {
    const current=this.context();
    if (this.closed || current.trusted !== true || current.scope !== "apps" || !invoker || current.actors?.shell !== invoker) return false;
    try {const shell=identity("shell",current.identities?.shell);return !captured || same(shell,captured.shell);} catch {return false;}
  }
  advanceUi() {
    if (this.uiVersion >= Number.MAX_SAFE_INTEGER) {this.closed=true;throw Error("Built-in UI session exhausted");}
    return ++this.uiVersion;
  }
  bump(capability) {
    if (this.epochs[capability] >= Number.MAX_SAFE_INTEGER) throw Error("Built-in access session exhausted");
    this.epochs[capability]++;
  }
  pause() {
    this.advanceUi();this.paused=true;this.pending=undefined;this.changing.clear();this.leases=new WeakSet();
    for (const capability of capabilities) this.bump(capability);
    this.wake();
  }
  adopt(raw, doc) {
    for (const capability of capabilities) if (!same(this.doc.rules[capability],doc.rules[capability])) this.bump(capability);
    this.raw=raw;this.doc=doc;
  }
  async refresh() {
    try {
      const raw=await this.store.read();
      this.adopt(raw,raw === undefined ? empty() : readBuiltinAccess(raw));
    } catch(error) {this.pause();throw error;}
  }
  async initialize() {return this.reload(true);}
  async reload(bootstrap = false) {
    const uiVersion=this.advanceUi();this.pending=undefined;this.leases=new WeakSet();
    for (const capability of capabilities) this.bump(capability);
    try {
      const context=this.context();
      const raw=await this.store.read();
      if (raw === undefined && bootstrap && !this.started && context.trusted === true && context.actors?.shell && (() => {try {identity("shell",context.identities?.shell);return true;} catch {return false;}})()) {
        const next=empty(), bindings={};
        // These two links already exist in the bundled Web workflow. Capture
        // their exact releases once; Books is always initially revoked.
        for (const capability of ["collect","save"]) {
          const binding=this.binding(capability,context);
          if (binding) {next.rules[capability].grant=binding.pair;bindings[capability]=binding;}
        }
        const shell=context.actors?.shell;
        await this.store.transact(undefined,next,() => !this.closed && this.uiVersion === uiVersion && this.context().actors?.shell === shell &&
          Object.entries(bindings).every(([cap,binding]) => this.matchesBinding(cap,binding)));
        this.adopt(next,next);
      } else this.adopt(raw,raw === undefined ? empty() : readBuiltinAccess(raw));
      this.started=true;this.paused=false;this.wake();return this.projection();
    } catch(error) {this.started=true;this.pause();throw error;}
  }
  allowed(capability) {
    const binding=this.binding(capability);
    return !this.closed && !this.paused && !this.changing.has(capability) && Boolean(binding && same(this.doc.rules[capability].grant,binding.pair));
  }
  projection() {
    const links=capabilities.map(capability => ({capability,version:1,caller:BUILTIN_LINKS[capability][0],provider:BUILTIN_LINKS[capability][1],
      available:!this.closed && !this.paused && !this.changing.has(capability) && Boolean(this.binding(capability)),allowed:this.allowed(capability),
      confirming:Boolean(this.pending?.capability === capability && this.ui(this.pending.invoker,this.pending) &&
        this.matchesBinding(capability,this.pending.binding) && same(this.doc.rules[capability],this.pending.rule))}));
    return {available:links.some(link => link.available),unreadable:this.paused,builtin:true,retryAvailable:!this.closed,links};
  }
  async review(capability, invoker) {
    known(capability);
    const binding=this.binding(capability), context=this.context();
    if (this.paused || this.changing.has(capability) || !binding || !this.ui(invoker)) throw Error("Built-in review unavailable");
    const uiVersion=this.advanceUi();this.pending=undefined;
    const shell=identity("shell",context.identities.shell);
    await this.refresh();
    if (this.uiVersion !== uiVersion || !this.ui(invoker,{shell}) || !this.matchesBinding(capability,binding)) throw Error("Built-in review scope changed");
    this.pending={capability,invoker,shell,binding,uiVersion,rule:clone(this.doc.rules[capability])};
    this.wake();return this.projection();
  }
  cancel() {this.advanceUi();this.pending=undefined;this.wake();}
  async confirm(capability, invoker) {
    known(capability);
    const pending=this.pending;
    if (this.paused || this.changing.has(capability) || !pending || pending.uiVersion !== this.uiVersion || pending.capability !== capability || pending.invoker !== invoker ||
      !this.ui(invoker,pending) || !this.matchesBinding(capability,pending.binding)) {this.cancel();throw Error("Built-in confirmation expired");}
    await this.refresh();
    if (pending.uiVersion !== this.uiVersion || !same(pending.rule,this.doc.rules[capability]) || !this.ui(invoker,pending) || !this.matchesBinding(capability,pending.binding)) {
      this.cancel();throw Error("Built-in confirmation changed");
    }
    const next=clone(this.doc), rule=next.rules[capability];
    if (rule.generation >= Number.MAX_SAFE_INTEGER) throw Error("Built-in generation exhausted");
    rule.generation++;rule.grant=pending.binding.pair;
    this.bump(capability);this.pending=undefined;this.changing.add(capability);this.wake();
    try {
      await this.store.transact(this.raw,next,() => !this.paused && this.uiVersion === pending.uiVersion && this.ui(invoker,pending) && this.matchesBinding(capability,pending.binding));
      this.adopt(next,next);this.changing.delete(capability);this.wake();return this.projection();
    } catch(error) {this.pause();throw error;}
  }
  async revoke(capability, invoker) {
    known(capability);
    if (this.paused || this.changing.has(capability) || !this.ui(invoker)) throw Error("Built-in revoke unavailable");
    const uiVersion=this.advanceUi();
    const shell=identity("shell",this.context().identities.shell);
    this.bump(capability);this.pending=undefined;this.changing.add(capability);this.wake();
    try {
      await this.refresh();
      if (this.uiVersion !== uiVersion || !this.ui(invoker,{shell})) throw Error("Built-in revoke scope changed");
      const next=clone(this.doc), rule=next.rules[capability];
      if (rule.generation >= Number.MAX_SAFE_INTEGER) throw Error("Built-in generation exhausted");
      rule.generation++;rule.grant=null;
      await this.store.transact(this.raw,next,() => !this.paused && this.uiVersion === uiVersion && this.ui(invoker,{shell}));
      this.adopt(next,next);this.changing.delete(capability);this.wake();return this.projection();
    } catch(error) {this.pause();throw error;}
  }
  async capture(capability) {
    known(capability);
    if (this.paused || this.closed) throw Error("Built-in access paused");
    const binding=this.binding(capability);
    if (!binding) throw Error("Built-in endpoint unavailable");
    await this.refresh();
    if (!this.allowed(capability) || !this.matchesBinding(capability,binding)) throw Error("Built-in sharing denied");
    const lease=Object.freeze({capability,binding,rule:clone(this.doc.rules[capability]),epoch:this.epochs[capability]});
    this.leases.add(lease);return lease;
  }
  valid(lease, document = this.doc) {
    return !this.closed && !this.paused && this.leases.has(lease) && this.epochs[lease.capability] === lease.epoch &&
      !this.changing.has(lease.capability) && same(document.rules[lease.capability],lease.rule) &&
      this.matchesBinding(lease.capability,lease.binding) && same(lease.rule.grant,lease.binding.pair);
  }
  async check(lease) {
    if (!this.valid(lease)) throw Error("Built-in delegation expired");
    await this.refresh();
    if (!this.valid(lease)) {this.leases.delete(lease);throw Error("Built-in delegation changed");}
    return true;
  }
  condition(lease) {
    return value => {
      try {return this.valid(lease,readBuiltinAccess(value));} catch {return false;}
    };
  }
  close() {this.closed=true;this.pause();}
}
