// Spec: docs/specs/node-compat.md
import {EventEmitter} from "node:events";

import {eventTargetSnapshots} from "./message-events.ts";
import {received} from "./argument-errors.ts";
import {setTargetLimit, targetLimit} from "./event-target-limits.ts";
import type {Emitter, Name} from "./event-iterator.ts";

import {validateMaxListeners} from "./listener-limit.ts";
import {addAbortListener, invalidArg} from "./event-abort-listener.ts";
export {addAbortListener};
export {abortError, on, onLine, once} from "./event-iterator.ts";

export function getEventListeners(emitter: Emitter, eventName: Name) {
  const source = emitter as EventEmitter;
  if (typeof source.listeners === "function") return source.listeners(eventName);
  const snapshot = eventTargetSnapshots(emitter, eventName);
  if (snapshot) return snapshot;
  throw invalidTarget("emitter", emitter);
}
function invalidTarget(name: string, value: unknown) {
  return invalidArg(`The "${name}" argument must be an instance of EventEmitter or EventTarget. Received ${received(value)}`);
}
export function getMaxListeners(target: Emitter) {
  if (typeof (target as EventEmitter | null)?.getMaxListeners === "function")
    return EventEmitter.prototype.getMaxListeners.call(target);
  const value=targetLimit(target);
  if (value === undefined) throw invalidTarget("emitter", target);
  return value;
}
export function setMaxListeners(count = EventEmitter.defaultMaxListeners, ...targets: Emitter[]) {
  validateMaxListeners(count);
  if (!targets.length) {
    EventEmitter.defaultMaxListeners = count;
    return;
  }
  for (const target of targets) {
    if (targetLimit(target) !== undefined) setTargetLimit(target, count);
    else if (typeof (target as EventEmitter | null)?.setMaxListeners === "function") (target as EventEmitter).setMaxListeners(count);
    else throw invalidTarget("eventTargets", target);
  }
}

import {AsyncResource} from "./async-hooks.cjs";

function privateMemberError(member: "asyncResource" | "eventEmitter") {
  const error = new TypeError(`Cannot read private member #${member} from an object whose class did not declare it`);
  // Preserve the actual SpiderMonkey frame names and script locations.
  if (error.stack) error.stack = error.stack.replace(/^([^@\n]*)@(.+?:\d+:\d+)$/gm,
    (_frame:string,name:string,location:string)=>"    at "+(name ? name+" ("+location+")" : location));
  return error;
}

class EventEmitterReferencingAsyncResource extends AsyncResource {
  readonly #eventEmitter: EventEmitterAsyncResource;
  constructor(emitter: EventEmitterAsyncResource, type: string, options?: {triggerAsyncId?:number; requireManualDestroy?:boolean}) {
    super(type, options);
    this.#eventEmitter = emitter;
  }
  get eventEmitter(): EventEmitterAsyncResource {
    if (!this || typeof this !== "object" || !(#eventEmitter in this)) {
      throw privateMemberError("eventEmitter");
    }
    return this.#eventEmitter;
  }
}

export class EventEmitterAsyncResource extends EventEmitter {
  readonly #asyncResource: EventEmitterReferencingAsyncResource;
  static #resourceOf(value:EventEmitterAsyncResource) {
    if (!value || typeof value !== "object" || !(#asyncResource in value)) {
      throw privateMemberError("asyncResource");
    }
    return value.#asyncResource;
  }
  get asyncResource() { return EventEmitterAsyncResource.#resourceOf(this); }
  constructor(options: string | {name?:string; captureRejections?:boolean; triggerAsyncId?:number; requireManualDestroy?:boolean} | undefined = undefined) {
    const settings = typeof options === "string" ? undefined : options;
    if (typeof options !== "string" && new.target === EventEmitterAsyncResource) {
      const value = settings?.name;
      if (typeof value !== "string") {
        throw invalidArg(`The "options.name" property must be of type string. Received ${received(value)}`);
      }
    }
    const name = typeof options === "string" ? options : settings?.name || new.target.name;
    super(settings);
    this.#asyncResource = new EventEmitterReferencingAsyncResource(this, name, settings);
  }
  override emit(name: string | symbol, ...args: unknown[]): boolean {
    const resource = EventEmitterAsyncResource.#resourceOf(this);
    const emit = super.emit;
    return resource.runInAsyncScope(emit, this, name, ...args);
  }
  emitDestroy() { EventEmitterAsyncResource.#resourceOf(this).emitDestroy(); }
  get asyncId() { return EventEmitterAsyncResource.#resourceOf(this).asyncId(); }
  get triggerAsyncId() { return EventEmitterAsyncResource.#resourceOf(this).triggerAsyncId(); }
}
