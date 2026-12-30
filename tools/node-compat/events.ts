// Spec: docs/specs/node-compat.md
import {EventEmitter} from "node:events";
import {received} from "./argument-errors.ts";
import {invalidArg} from "./event-abort-listener.ts";
export {addAbortListener} from "./event-abort-listener.ts";
export {abortError, on, onLine, once} from "./event-iterator.ts";
export {getEventListeners, getMaxListeners, setMaxListeners} from "./event-listeners.ts";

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
