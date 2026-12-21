// Spec: docs/specs/node-compat.md
// Expose the actual guest constructors and live listener counts to upstream probes.
'use strict';

const events = process.getBuiltinModule('events');
const { getEventListeners } = events;
const kEvents = Symbol('kEvents');
const kWeakHandler = Symbol.for('cavetto.events.weakHandler');
const validTargets = new WeakSet();

function check(target) {
  if (!validTargets.has(target)) {
    throw Object.assign(new TypeError('Value of "this" must be of type EventTarget'), { code: 'ERR_INVALID_THIS' });
  }
}

class NodeEventTarget extends globalThis.EventTarget {
  #names = new Set();
  constructor(...args) {
    super(...args);
    validTargets.add(this);
  }
  addEventListener(type, listener, options) {
    check(this);
    const result = super.addEventListener(type, listener, options);
    if (typeof type === 'string' && listener) this.#names.add(type);
    return result;
  }
  removeEventListener(type, listener, options) {
    check(this);
    return super.removeEventListener(type, listener, options);
  }
  on(type, listener) { check(this); this.addEventListener(type, listener); return this; }
  addListener(type, listener) { check(this); this.addEventListener(type, listener); return this; }
  once(type, listener) { check(this); this.addEventListener(type, listener, { once: true }); return this; }
  off(type, listener) { check(this); this.removeEventListener(type, listener); return this; }
  removeListener(type, listener) { check(this); this.removeEventListener(type, listener); return this; }
  emit(type, data) { check(this); return this.dispatchEvent(new CustomEvent(type, { detail: data })); }
  listenerCount(type) { check(this); return getEventListeners(this, type).length; }
  eventNames() { check(this); return [...this.#names].filter(name => this.listenerCount(name) > 0); }
  removeAllListeners(type) {
    check(this);
    const names = type === undefined ? this.eventNames() : [type];
    for (const name of names) {
      for (const listener of getEventListeners(this, name)) {
        this.removeEventListener(name, listener, false);
        this.removeEventListener(name, listener, true);
      }
    }
    return this;
  }
  getMaxListeners() { check(this); return this[events.EventEmitter.kMaxEventTargetListeners]; }
  setMaxListeners(n) { check(this); events.setMaxListeners(n, this); return this; }
}

// The upstream iterator checks abort registrations before and after cleanup.
// Take a fresh snapshot from the real signal on every access.
const abortListenersDescriptor = {
  get() {
    const abort = getEventListeners(this, 'abort');
    return abort.length ? new Map([['abort', new Set(abort)]]) : new Map();
  },
};
Object.defineProperty(AbortSignal.prototype, kEvents, abortListenersDescriptor);

module.exports = {
  Event: globalThis.Event,
  CustomEvent: globalThis.CustomEvent,
  EventTarget: globalThis.EventTarget,
  NodeEventTarget,
  kEvents,
  kWeakHandler,
};
