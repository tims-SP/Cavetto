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
// Images supplies a release identity for the single-share flow. It does not
// add a persistent policy rule to BUILTIN_LINKS.
const roles = new Set(["shell","images",...Object.values(BUILTIN_LINKS).flat()]);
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
  accepts(cap, incoming) {
    if (!this.observed.has(cap)) return true;
    const current=this.doc.rules[cap];
    if (incoming.generation === current.generation && !same(incoming,current)) throw Error("Built-in access changed without a new generation");
    return incoming.generation >= current.generation;
  }
  adopt(raw) {
    // Preserve the published snapshot for CAS across incremental reads.
    const doc=raw === undefined ? empty() : readBuiltinAccess(raw);
    if ((raw === undefined && this.raw !== undefined) || capabilities.some(cap => !this.accepts(cap,doc.rules[cap]))) {
      throw Error("Built-in access policy regressed");
    }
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
        if (!this.accepts(cap,incoming)) {
          complete=false;
          if (sequence >= this.reads[cap]) {this.uncertain.add(cap);this.bump(cap);}
          continue;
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
    const context=this.context(), invoker=context.actors?.shell;
    if (!bootstrap && !this.ui(invoker)) throw Error("Built-in retry unavailable");
    const scope=bootstrap ? undefined : {shell:identity("shell",context.identities.shell)};
    this.paused=true;this.changing.clear(); // Retire pending confirmations before reading durable policy.
    const session=++this.session, versions={...this.mutations}, uiVersion=this.advanceUi();this.pending=undefined;this.leases=new WeakSet();
    for (const capability of capabilities) this.bump(capability);
    const current=() => !this.closed && session === this.session && capabilities.every(cap => versions[cap] === this.mutations[cap]);
    const check=() => {
      if (!current() || (scope && (uiVersion !== this.uiVersion || !this.ui(invoker,scope)))) throw Error("Built-in reload superseded");
    };
    try {
      const raw=await this.store.read();
      check();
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
        check();
        this.adopt(next);
      } else this.adopt(raw);
      const denials=readBuiltinDenials(await this.store.readDenials?.());
      check();
      // Bootstrap may have just created generation zero. That new grant
      // cannot attest to an update from a previous page.
      this.restoredSaveGeneration=bootstrap && raw !== undefined ? this.doc.rules.save.generation : undefined;
      this.started=true;
      return this.resume(denials);
    } catch(error) {if (current()) {this.started=true;this.pause();}throw error;}
  }
  resume(denials) {
    for (const cap of denials) this.denied.add(cap);
    this.revocation=[...this.denied].find(cap => this.doc.rules[cap].grant !== null);
    this.paused=Boolean(this.revocation);
    this.wake();
    return this.projection();
  }
  allowed(capability) {
    const binding=this.binding(capability);
    return !this.closed && !this.paused && !this.changing.has(capability) && !this.uncertain.has(capability) && !this.denied.has(capability) && Boolean(binding && same(this.doc.rules[capability].grant,binding.pair));
  }
  projection(invoker = this.pending?.invoker) {
    const pending=this.pending;
    const links=capabilities.map(capability => {
      const [caller,provider]=BUILTIN_LINKS[capability];
      const binding=this.binding(capability), rule=this.doc.rules[capability];
      const ready=!this.closed && !this.paused && !this.changing.has(capability);
      const confirming=Boolean(pending?.capability === capability && pending.invoker === invoker && this.ui(invoker,pending) &&
        this.matchesBinding(capability,pending.binding) && same(rule,pending.rule));
      const revokeSaved=ready && !confirming && !this.revocation && capability !== "collect" && !this.uncertain.has(capability) &&
        rule.grant !== null && !same(rule.grant,binding?.pair) && this.ui(invoker);
      return {capability,version:1,caller,provider,available:ready && Boolean(binding),allowed:this.allowed(capability),confirming,revokeSaved};
    });
    return {available:links.some(link => link.available),unreadable:this.paused && !this.revocation,builtin:true,retryRevoke:this.revocation,retryAvailable:!this.closed && !this.revocation,links};
  }
  async review(capability, invoker) {
    known(capability);
    const binding=this.binding(capability), context=this.context();
    if (this.paused || this.revocation || this.changing.has(capability) || !binding || !this.ui(invoker)) throw Error("Built-in review unavailable");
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
    // A stale confirmation must not cancel the revocation's own UI guard.
    if (this.revocation) throw Error("Built-in confirmation expired");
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
      const current=() => !this.paused && this.uiVersion === pending.uiVersion && this.ui(invoker,pending) && this.matchesBinding(capability,pending.binding);
      await this.store.transact(this.raw,next,current);
      if (!current()) throw Error("Built-in confirmation superseded");
      if (this.denied.has(capability)) {
        try {
          await this.store.writeDenial?.(capability,false,current);
          if (!current()) throw Error("Built-in confirmation superseded");
        } catch(error) {if (!this.closed && session === this.session) this.revocation=capability;throw error;}
        this.denied.delete(capability);
      }
      this.mutations[capability]++;this.adopt(next);this.changing.delete(capability);this.wake();return this.projection();
    } catch(error) {if (!this.closed && session === this.session) this.pause();throw error;}
  }
  async revoke(capability, invoker) {
    known(capability);
    if ((this.revocation && this.revocation !== capability) || this.changing.has(capability) || !this.ui(invoker)) throw Error("Built-in revoke unavailable");
    this.revocation=capability;this.denied.add(capability);
    const session=this.session, uiVersion=this.advanceUi();
    const shell=identity("shell",this.context().identities.shell);
    this.bump(capability);this.mutations[capability]++;this.pending=undefined;this.changing.add(capability);this.wake();
    try {
      await this.store.writeDenial?.(capability,true,() => !this.closed && this.uiVersion === uiVersion && this.ui(invoker,{shell}));
      // Revoking during a failed or pending reload must not revive another saved denial.
      const denials=this.paused ? readBuiltinDenials(await this.store.readDenials?.()) : [];
      const accepted=await this.refresh(capability);
      if (accepted.size !== capabilities.length) throw Error("Built-in revoke read superseded");
      if (this.uiVersion !== uiVersion || !this.ui(invoker,{shell})) throw Error("Built-in revoke scope changed");
      const next=clone(this.doc), rule=next.rules[capability];
      if (rule.generation >= Number.MAX_SAFE_INTEGER) throw Error("Built-in generation exhausted");
      rule.generation++;rule.grant=null;
      await this.store.transact(this.raw,next,() => !this.closed && this.uiVersion === uiVersion && this.ui(invoker,{shell}));
      if (this.closed || session !== this.session) throw Error("Built-in revoke superseded");
      this.mutations[capability]++;
      this.adopt(next);
      this.changing.delete(capability);
      return this.resume(denials);
    } catch(error) {if (!this.closed && session === this.session) this.pause();throw error;}
  }
  // An Activity reminder is a read-only comparison. Never acquire a new
  // Files delegation or change the active policy on a failed lookup.
  async reviewSaveAllowed(generation, board, files) {
    if (generation !== this.restoredSaveGeneration || !Number.isSafeInteger(generation)) return false;
    try {
      const binding=this.binding("save"), session=this.session, epoch=this.epochs.save;
      const current=() => session === this.session && epoch === this.epochs.save &&
        this.allowed("save") && this.doc.rules.save.generation === generation &&
        this.matchesBinding("save",binding);
      if (!binding || binding.pair.caller.digest !== board || binding.pair.provider.digest !== files ||
          !current()) return false;
      const stored=readBuiltinAccess(await this.store.read());
      const denied=readBuiltinDenials(await this.store.readDenials());
      return !denied.includes("save") && same(stored.rules.save,this.doc.rules.save) && current();
    } catch {return false;}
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
    if (this.closed || this.paused || !this.leases.has(lease)) return false;
    // A release grant can survive a remount. A delegation observed against
    // another VM must not revive if the original object becomes visible again.
    if (!this.matchesBinding(lease.capability,lease.binding)) {
      this.leases.delete(lease);
      return false;
    }
    return this.epochs[lease.capability] === lease.epoch &&
      !this.changing.has(lease.capability) && !this.denied.has(lease.capability) && !this.uncertain.has(lease.capability) && same(document.rules[lease.capability],lease.rule) &&
      same(lease.rule.grant,lease.binding.pair);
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

// Editing has an independent, opt-in lease. Its generation is committed in
// one private policy record, so no Files or Books connection can grant it.
export const BOARD_EDIT_ACCESS = "board-edit-access.json";
export const BOARD_EDITS = "board-edits.json";
const EDIT_ACCESS_LIMIT = 4096;
const EDIT_LIMIT = 512 * 1024;
const EDIT_TEXT_LIMIT = 16 * 1024;
export const BOARD_EDIT_SNAPSHOT = Symbol("read Board editing snapshot");
export const BOARD_EDIT_READS = Object.freeze({
  [BOARD_EDIT_ACCESS]:EDIT_ACCESS_LIMIT, [BOARD_EDITS]:EDIT_LIMIT, "board.json":524288,
});
const textFits = text => typeof text === "string" && !/[\uD800-\uDFFF]/u.test(text) &&
  new TextEncoder().encode(text).length <= EDIT_TEXT_LIMIT;

function editAccess(raw) {
  if (raw === undefined) return {version:1,generation:0,binding:null};
  if (!fields(raw,["version","generation","binding"]) || raw.version !== 1 ||
      !Number.isSafeInteger(raw.generation) || raw.generation < 0 ||
      (raw.binding !== null && (typeof raw.binding !== "string" || !/^[0-9a-f]{64}\/[0-9a-f]{64}$/.test(raw.binding)))) throw Error("Invalid editing access");
  return raw;
}

function edits(raw) {
  if (raw === undefined) return {version:1,articles:{}};
  if (!fields(raw,["version","articles"]) || raw.version !== 1 || !object(raw.articles) ||
      Object.entries(raw.articles).some(([id,record]) => !hex(id) || !fields(record,["revision","text"]) ||
        typeof record.revision !== "string" || !/^[0-9a-f-]{36}$/.test(record.revision) || !textFits(record.text))) {
    throw Error("Invalid saved article copies");
  }
  return raw;
}

export class BoardEditing {
  constructor(library, binding, selection, apps) {
    this.library=library; this.binding=binding; this.selection=selection; this.apps=apps;
    this.ready=false; this.paused=null; this.offer=undefined; this.review=undefined;
  }
  async refresh() {
    try {
      const raw=await this.library.read(BOARD_EDIT_ACCESS,undefined,EDIT_ACCESS_LIMIT);
      const rule=editAccess(raw);
      if (this.rule && (rule.generation < this.rule.generation ||
          (rule.generation === this.rule.generation && !same(rule,this.rule)))) throw Error("Editing access changed without a new generation");
      this.raw=raw; this.rule=rule; this.ready=true;
      // A recorded denial retires this tab's pending revoke. A replacement grant alone does not.
      if (rule.binding === null) this.paused=null;
    } catch {
      this.ready=false;
    }
    if (!this.valid(this.offer)) this.offer=undefined;
  }
  cancel() {this.review=this.changeRequest=undefined;}
  retire() {this.offer=undefined;}
  revokeFailed() {return !!this.paused && same(this.paused,this.rule);}
  projection(invoker = this.review?.invoker) {
    const binding=this.binding();
    const allowed=this.ready && !this.paused && Boolean(binding && binding === this.rule?.binding);
    const revokeFailed=this.revokeFailed();
    const confirming=Boolean(this.review && this.review.invoker === invoker && this.apps(invoker) &&
      this.review.binding === binding && same(this.review.raw,this.raw));
    return {capability:"board_edit",version:1,caller:"staging-board",provider:"staging-board",
      available:this.ready && Boolean(binding) && !revokeFailed,
      allowed, revokeFailed, confirming,
      revokeSaved:Boolean(this.ready && !allowed && !confirming && !revokeFailed && this.rule?.binding && invoker && this.apps(invoker))};
  }
  async change(operation, invoker) {
    const binding=this.binding(), revoke=operation === "revoke", previous=this.rule;
    // A revoke targets the displayed rule even when its endpoint is no longer live.
    const permitted=()=>revoke || !this.revokeFailed();
    if (!(revoke ? previous?.binding : binding) || !this.apps(invoker) ||
        !["allow","confirm","revoke"].includes(operation) || !permitted()) throw Error("Editing access is unavailable");
    const review=this.review, request={};
    this.review=undefined;
    this.changeRequest=request;
    const current=()=>this.changeRequest === request && this.apps(invoker) && (revoke || this.binding() === binding);
    const scope=()=>current() && permitted();
    if (revoke) {this.retire();this.paused=previous;}
    await this.refresh();
    if (!this.ready || !scope()) throw Error("Editing access is unavailable");
    if (revoke && !same(previous,this.rule)) return;
    if (operation === "allow") {
      this.review={binding,invoker,raw:this.raw};
      return;
    }
    if (operation === "confirm" && (!review || review.invoker !== invoker ||
        review.binding !== binding || !same(review.raw,this.raw))) throw Error("Editing review expired");
    if (!Number.isSafeInteger(this.rule.generation + 1)) throw Error("Editing generation exhausted");
    const next={version:1,generation:this.rule.generation+1,binding:operation === "confirm" ? binding : null};
    await this.library.compareAndStore(BOARD_EDIT_ACCESS,this.raw,next,EDIT_ACCESS_LIMIT,scope);
    // Do not reopen an older grant while the committed generation is being read back.
    await this.refresh();
    // A new, explicitly confirmed grant can itself match the paused binding.
    if (current() && this.ready && same(this.rule,next)) this.paused=null;
  }
  valid(offer) {
    if (!offer || !this.ready || this.paused || this.rule.binding !== this.binding() ||
        !this.rule.binding || this.rule.generation !== offer.generation) return false;
    const source=this.selection();
    return source?.id === offer.id && source.entry === offer.entry && source.vm === offer.vm &&
      source.feedRevision === offer.feedRevision && same(source.board,offer.board);
  }
  payload() {
    const source=this.selection();
    if (!source || !this.ready || this.paused || !this.rule.binding ||
        this.rule.binding !== this.binding()) {
      this.retire();
      return;
    }
    if (!this.valid(this.offer)) {
      this.offer={...source,generation:this.rule.generation,grant:crypto.randomUUID(),last:0};
    }
    const {id,grant,document}=this.offer;
    return {id,grant,...(document ? {document} : {})};
  }
  async open(request) {
    await this.refresh();
    const offer=this.offer;
    if (!this.valid(offer) || offer.opening || offer.id !== request.id ||
        offer.grant !== request.grant) throw Error("Editing offer expired");
    offer.opening=true;
    offer.document=undefined;
    try {
      const snapshot=await this.library[BOARD_EDIT_SNAPSHOT]();
      if (this.offer !== offer || !this.valid(offer) ||
          !same(snapshot[BOARD_EDIT_ACCESS],this.raw) || !same(snapshot["board.json"],offer.board)) {
        throw Error("Editing selection or access changed");
      }
      const saved=edits(snapshot[BOARD_EDITS]).articles[offer.id];
      const text=saved?.text ?? offer.entry.text;
      if (!textFits(text)) throw Error("Article copy exceeds the editing limit");
      offer.last=0;
      offer.document={session:crypto.randomUUID(),revision:saved?.revision ?? null,text};
    } finally {offer.opening=false;}
  }
  claimSave(request) {
    const offer=this.offer, document=offer?.document;
    if (!this.valid(offer) || !document || offer.id !== request.id || offer.grant !== request.grant ||
        document.session !== request.session || !Number.isSafeInteger(request.request) ||
        request.request !== offer.last + 1) return;
    offer.last=request.request;
    return document;
  }
  rejectSave(request) {
    // A rejected page operation must settle only its own live draft.
    const document=this.claimSave(request);
    if (document) document.result={request:request.request,status:document.result?.status === "conflict" ? "conflict" : "failed"};
  }
  async save(request) {
    const offer=this.offer, document=this.claimSave(request);
    requireEditScope(document);
    const result=status=>{document.result={request:request.request,status};};
    if (request.revision !== document.revision || document.result?.status === "conflict") {result("conflict");return;}
    if (!textFits(request.text)) {result("failed");return;}
    let saved, conflict=false;
    const guard=()=>this.offer === offer && offer.document === document && this.valid(offer);
    try {
      await this.refresh();
      requireEditScope(guard());
      const raw=await this.library.read(BOARD_EDITS,undefined,EDIT_LIMIT);
      saved=edits(raw);
      if ((saved.articles[offer.id]?.revision ?? null) !== document.revision) {result("conflict");return;}
      const revision=crypto.randomUUID();
      const next={version:1,articles:{...saved.articles,[offer.id]:{revision,text:request.text}}};
      await this.library.compareAndStoreAuthorized(BOARD_EDITS,raw,next,EDIT_LIMIT,guard,[
        {key:BOARD_EDIT_ACCESS,limit:EDIT_ACCESS_LIMIT,condition:value=>same(value,this.raw) && guard()},
        {key:"board.json",limit:524288,condition:value=>{conflict=!same(value,offer.board);return !conflict;}},
      ]);
      document.revision=revision;document.text=request.text;result("saved");
    } catch {
      // A failed initial read has no baseline. A sibling copy can also
      // change the shared file without invalidating this editor's revision.
      if (saved && !conflict && guard()) {
        try {
          const current=edits(await this.library.read(BOARD_EDITS,undefined,EDIT_LIMIT));
          conflict=!same(saved.articles[offer.id],current.articles[offer.id]);
        } catch { /* A failed read cannot authorize replacing saved copies. */ }
      }
      result(conflict ? "conflict" : "failed");
    }
  }
}

function requireEditScope(valid) {
  if (!valid) throw Error("Editing request expired");
}
