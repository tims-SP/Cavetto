// Spec: docs/specs/node-compat.md
import {EventEmitter} from "node:events";
import {AsyncLocalStorage} from "./async-hooks.cjs";

type Member = {domain?: Domain | null};
type Callback = (this: unknown, ...args: unknown[]) => unknown;
const scopes = new AsyncLocalStorage();
const stack = (): Domain[] => scopes.getStore() ?? [];
let entered = false;
const current = () => stack().at(-1) ?? (entered ? undefined : null);

function setDomain(member: Member, domain: Domain | null) {
  Object.defineProperty(member, "domain", {value: domain, writable: true, configurable: true});
}

export class Domain extends EventEmitter {
  declare domain: Domain | null;
  readonly members: Member[] = [];

  enter() {
    entered = true;
    scopes.enterWith([...stack(), this]);
  }
  exit() {
    const active = stack();
    const index = active.lastIndexOf(this);
    if (index !== -1) scopes.enterWith(active.slice(0, index));
  }
  add(member: Member) {
    if (member.domain === this) return;
    if (member instanceof Domain) {
      for (let parent: Domain | null = this; parent; parent = parent.domain) {
        if (parent === member) return;
      }
    }
    member.domain?.remove(member);
    setDomain(member, this);
    this.members.push(member);
  }
  remove(member: Member) {
    const index = this.members.indexOf(member);
    if (index >= 0) this.members.splice(index, 1);
    if (member.domain === this) setDomain(member, null);
  }
  run(fn: Callback, ...args: unknown[]) {
    this.enter();
    try { return Reflect.apply(fn, this, args); }
    finally { this.exit(); }
  }
  bind(fn: Callback) {
    const owner = this;
    function runBound(this: unknown, ...args: unknown[]) {
      return owner.run(() => Reflect.apply(fn, this, args));
    }
    Object.defineProperty(runBound, "domain", {value: owner});
    return runBound;
  }
  intercept(fn: Callback) {
    const owner = this;
    return function runIntercepted(this: unknown, err: unknown, ...args: unknown[]) {
      if (err instanceof Error) {
        Object.assign(err, {domain: owner, domainBound: fn, domainThrown: false});
        owner.emit("error", err);
        return;
      }
      return owner.run(() => Reflect.apply(fn, this, args));
    };
  }
}

Object.defineProperty(Domain.prototype,"members",{value:undefined,enumerable:true,writable:true,configurable:true});

export function installDomains() {
  const events = EventEmitter as typeof EventEmitter & {init(this: EventEmitter, options?: unknown): void; usingDomains: boolean};
  const init = events.init;
  const emit = events.prototype.emit;
  events.usingDomains = true;
  events.init = function(this: EventEmitter, options?: unknown) {
    init.call(this,options);
    setDomain(this as Member, this instanceof Domain ? null : current() ?? null);
  };
  events.prototype.emit = function(this: EventEmitter & Member, name: string | symbol, ...args: unknown[]): boolean {
    const domain = this.domain;
    if (!domain) return emit.call(this, name, ...args);
    if (name === "error" && this.listenerCount(name) === 0) {
      const error = args[0] || new Error("Unhandled error.");
      if (error instanceof Error) Object.assign(error, {domain, domainEmitter: this, domainThrown: false});
      domain.emit(name, error);
      return false;
    }
    if (Object.is(this, process)) return emit.call(this, name, ...args);
    domain.enter();
    try { return emit.call(this, name, ...args); }
    finally { domain.exit(); }
  };
  Object.defineProperty(process, "domain", {get: current, configurable: true});
  const create = () => new Domain();
  return {Domain, create, createDomain: create, get active() { return current(); }, get _stack() { return stack(); }};
}
