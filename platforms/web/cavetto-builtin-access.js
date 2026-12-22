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
export const BUILTIN_DENIAL_KEY = "builtin-denial-intent.json";
export function readBuiltinDenials(value) {
  if (value === undefined) return [];
  if (!value || value.version !== 1 || Object.keys(value).sort().join() !== "denied,version" || !Array.isArray(value.denied) ||
      value.denied.length > capabilities.length || new Set(value.denied).size !== value.denied.length || value.denied.some(cap => !capabilities.includes(cap))) throw Error("Unreadable revocation intent");
  return value.denied;
}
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
    this.denied=new Set();this.revocation=undefined;this.paused=false;this.started=false;this.closed=false;this.pending=undefined;this.uiVersion=0;
    this.epochs=Object.fromEntries(capabilities.map(cap => [cap,0]));this.leases=new WeakSet();this.changing=new Set();
    this.mutations=Object.fromEntries(capabilities.map(cap => [cap,0]));this.reads=Object.fromEntries(capabilities.map(cap => [cap,0]));
    this.observed=new Set();this.uncertain=new Set();this.session=0;this.readSequence=0;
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
    this.session++;this.advanceUi();this.paused=true;this.pending=undefined;this.changing.clear();this.leases=new WeakSet();
    for (const capability of capabilities) this.bump(capability);
    this.wake();
  }
  adopt(raw, doc) {
    for (const capability of capabilities) if (!same(this.doc.rules[capability],doc.rules[capability])) this.bump(capability);
    this.raw=raw;this.doc=doc;this.uncertain.clear();
    for (const capability of capabilities) this.observed.add(capability);
  }
  async refresh(capability) {
    const session=this.session, versions={...this.mutations}, sequence=++this.readSequence;
    const relevant=capability ? [capability] : capabilities;
    const obsolete=() => this.closed || session !== this.session || relevant.some(cap => versions[cap] !== this.mutations[cap]);
    try {
      const raw=await this.store.read();
      if (obsolete()) return new Set();
      if (raw === undefined && this.raw !== undefined) throw Error("Built-in access policy disappeared");
      const doc=raw === undefined ? empty() : readBuiltinAccess(raw), accepted=new Set();
      let complete=true;
      for (const cap of capabilities) {
        if (versions[cap] !== this.mutations[cap]) {complete=false;continue;}
        const incoming=doc.rules[cap], current=this.doc.rules[cap];
        if (this.observed.has(cap) && incoming.generation < current.generation) {
          complete=false;
          if (sequence >= this.reads[cap]) {this.uncertain.add(cap);this.bump(cap);}
          continue;
        }
        if (this.observed.has(cap) && incoming.generation === current.generation && !same(incoming,current)) {
          throw Error("Built-in access changed without a new generation");
        }
        if (!same(incoming,current)) this.bump(cap);
        this.doc.rules[cap]=incoming;this.observed.add(cap);this.uncertain.delete(cap);
        this.reads[cap]=Math.max(sequence,this.reads[cap]);accepted.add(cap);
      }
      // A partly obsolete response may refresh an unrelated connection, but
      // can never become the whole-document CAS baseline for a later write.
      if (complete) this.raw=raw;
      return accepted;
    } catch(error) {
      if (obsolete()) return new Set();
      this.pause();throw error;
    }
  }
  async initialize() {return this.reload(true);}
  async reload(bootstrap = false) {
    if (this.revocation) return this.projection();
    this.paused=true; // Do not expose old grants while the durable denial read is pending.
    const session=++this.session, versions={...this.mutations}, uiVersion=this.advanceUi();this.pending=undefined;this.leases=new WeakSet();
    for (const capability of capabilities) this.bump(capability);
    try {
      const context=this.context();
      const raw=await this.store.read();
      if (this.closed || session !== this.session || capabilities.some(cap => versions[cap] !== this.mutations[cap])) throw Error("Built-in reload superseded");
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
        if (this.closed || session !== this.session || capabilities.some(cap => versions[cap] !== this.mutations[cap])) throw Error("Built-in reload superseded");
        this.adopt(next,next);
      } else this.adopt(raw,raw === undefined ? empty() : readBuiltinAccess(raw));
      const denials=readBuiltinDenials(await this.store.readDenials?.());
      if (this.closed || session !== this.session || capabilities.some(cap => versions[cap] !== this.mutations[cap])) throw Error("Built-in denial read superseded");
      for (const cap of denials) this.denied.add(cap);
      this.revocation=[...this.denied].find(cap => this.doc.rules[cap].grant !== null);
      this.started=true;this.paused=Boolean(this.revocation);this.wake();return this.projection();
    } catch(error) {if (!this.closed && session === this.session && capabilities.every(cap => versions[cap] === this.mutations[cap])) {this.started=true;this.pause();}throw error;}
  }
  allowed(capability) {
    const binding=this.binding(capability);
    return !this.closed && !this.paused && !this.changing.has(capability) && !this.uncertain.has(capability) && !this.denied.has(capability) && Boolean(binding && same(this.doc.rules[capability].grant,binding.pair));
  }
  projection() {
    const links=capabilities.map(capability => ({capability,version:1,caller:BUILTIN_LINKS[capability][0],provider:BUILTIN_LINKS[capability][1],
      available:!this.closed && !this.paused && !this.changing.has(capability) && Boolean(this.binding(capability)),allowed:this.allowed(capability),
      confirming:Boolean(this.pending?.capability === capability && this.ui(this.pending.invoker,this.pending) &&
        this.matchesBinding(capability,this.pending.binding) && same(this.doc.rules[capability],this.pending.rule))}));
    return {available:links.some(link => link.available),unreadable:this.paused && !this.revocation,builtin:true,retryRevoke:this.revocation,retryAvailable:!this.closed && !this.revocation,links};
  }
  async review(capability, invoker) {
    known(capability);
    const binding=this.binding(capability), context=this.context();
    if (this.paused || this.changing.has(capability) || !binding || !this.ui(invoker)) throw Error("Built-in review unavailable");
    const uiVersion=this.advanceUi();this.pending=undefined;
    const shell=identity("shell",context.identities.shell);
    const accepted=await this.refresh(capability);
    if (!accepted.has(capability) || this.uiVersion !== uiVersion || !this.ui(invoker,{shell}) || !this.matchesBinding(capability,binding)) throw Error("Built-in review scope changed");
    this.pending={capability,invoker,shell,binding,uiVersion,rule:clone(this.doc.rules[capability])};
    this.wake();return this.projection();
  }
  cancel() {this.advanceUi();this.pending=undefined;this.wake();}
  async confirm(capability, invoker) {
    known(capability);
    const pending=this.pending;
    if (this.paused || this.changing.has(capability) || !pending || pending.uiVersion !== this.uiVersion || pending.capability !== capability || pending.invoker !== invoker ||
      !this.ui(invoker,pending) || !this.matchesBinding(capability,pending.binding)) {this.cancel();throw Error("Built-in confirmation expired");}
    const session=this.session, accepted=await this.refresh(capability);
    if (accepted.size !== capabilities.length || pending.uiVersion !== this.uiVersion || !same(pending.rule,this.doc.rules[capability]) || !this.ui(invoker,pending) || !this.matchesBinding(capability,pending.binding)) {
      if (this.pending === pending) this.cancel();throw Error("Built-in confirmation changed");
    }
    const next=clone(this.doc), rule=next.rules[capability];
    if (rule.generation >= Number.MAX_SAFE_INTEGER) throw Error("Built-in generation exhausted");
    rule.generation++;rule.grant=pending.binding.pair;
    this.bump(capability);this.mutations[capability]++;this.pending=undefined;this.changing.add(capability);this.wake();
    try {
      await this.store.transact(this.raw,next,() => !this.paused && this.uiVersion === pending.uiVersion && this.ui(invoker,pending) && this.matchesBinding(capability,pending.binding));
      if (this.closed || session !== this.session) throw Error("Built-in confirmation superseded");
      if (this.denied.has(capability)) {
        try {await this.store.writeDenial?.(capability,false,() => !this.closed && this.uiVersion === pending.uiVersion && this.ui(invoker,pending));}
        catch(error) {this.revocation=capability;throw error;}
        this.denied.delete(capability);
      }
      this.mutations[capability]++;this.adopt(next,next);this.changing.delete(capability);this.wake();return this.projection();
    } catch(error) {if (!this.closed && session === this.session) this.pause();throw error;}
  }
  async revoke(capability, invoker) {
    known(capability);
    if ((this.paused && this.revocation && this.revocation !== capability) || this.changing.has(capability) || !this.ui(invoker)) throw Error("Built-in revoke unavailable");
    this.revocation=capability;this.denied.add(capability);
    const session=this.session, uiVersion=this.advanceUi();
    const shell=identity("shell",this.context().identities.shell);
    this.bump(capability);this.mutations[capability]++;this.pending=undefined;this.changing.add(capability);this.wake();
    try {
      await this.store.writeDenial?.(capability,true,() => !this.closed && this.uiVersion === uiVersion && this.ui(invoker,{shell}));
      const accepted=await this.refresh(capability);
      if (accepted.size !== capabilities.length) throw Error("Built-in revoke read superseded");
      if (this.uiVersion !== uiVersion || !this.ui(invoker,{shell})) throw Error("Built-in revoke scope changed");
      const next=clone(this.doc), rule=next.rules[capability];
      if (rule.generation >= Number.MAX_SAFE_INTEGER) throw Error("Built-in generation exhausted");
      rule.generation++;rule.grant=null;
      await this.store.transact(this.raw,next,() => !this.closed && this.uiVersion === uiVersion && this.ui(invoker,{shell}));
      if (this.closed || session !== this.session) throw Error("Built-in revoke superseded");
      this.mutations[capability]++;this.adopt(next,next);this.revocation=[...this.denied].find(cap => this.doc.rules[cap].grant !== null);this.paused=Boolean(this.revocation);this.changing.delete(capability);this.wake();return this.projection();
    } catch(error) {if (!this.closed && session === this.session) this.pause();throw error;}
  }
  async capture(capability) {
    known(capability);
    if (this.paused || this.closed) throw Error("Built-in access paused");
    const session=this.session, epoch=this.epochs[capability], binding=this.binding(capability);
    if (!binding) throw Error("Built-in endpoint unavailable");
    const accepted=await this.refresh(capability);
    if (session !== this.session || epoch !== this.epochs[capability] || !accepted.has(capability) || !this.allowed(capability) || !this.matchesBinding(capability,binding)) throw Error("Built-in sharing denied");
    const lease=Object.freeze({capability,binding,rule:clone(this.doc.rules[capability]),epoch:this.epochs[capability]});
    this.leases.add(lease);return lease;
  }
  valid(lease, document = this.doc) {
    return !this.closed && !this.paused && this.leases.has(lease) && this.epochs[lease.capability] === lease.epoch &&
      !this.changing.has(lease.capability) && !this.denied.has(lease.capability) && !this.uncertain.has(lease.capability) && same(document.rules[lease.capability],lease.rule) &&
      this.matchesBinding(lease.capability,lease.binding) && same(lease.rule.grant,lease.binding.pair);
  }
  async check(lease) {
    if (!this.valid(lease)) throw Error("Built-in delegation expired");
    const accepted=await this.refresh(lease.capability);
    if (!accepted.has(lease.capability) || !this.valid(lease)) {this.leases.delete(lease);throw Error("Built-in delegation changed");}
    return true;
  }
  condition(lease) {
    return value => {
      try {return this.valid(lease,readBuiltinAccess(value));} catch {return false;}
    };
  }
  close() {this.closed=true;this.pause();}
}
