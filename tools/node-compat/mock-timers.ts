// Spec: docs/specs/node-compat.md
import {promisify} from "node:util";
import {timeoutMethod} from "./abort.ts";
import {received} from "./argument-errors.ts";
import {checkTime, invalidState, MockClock} from "./mock-clock.ts";
import {mockDate} from "./mock-date.ts";
import {wait} from "./timer-wait.cjs";

const supported = ["setTimeout","setInterval","setImmediate","Date","scheduler.wait","AbortSignal.timeout"] as const;
type Api = typeof supported[number];
type Options = {apis?:readonly Api[]; now?:number|Date};
type Restore = () => void;
const dateTime = Date.prototype.getTime;
// This module is instantiated in the application's own bootstrap realm.
const active = new Set<Api>();

function invalid(name:string, expected:string, value:unknown):never {
  throw Object.assign(new TypeError('The "' + name + '" argument must be ' + expected + '. Received ' + received(value)),
    {code:"ERR_INVALID_ARG_TYPE"});
}

function select(apis:readonly Api[] = supported): Set<Api> {
  if (!Array.isArray(apis)) invalid("options.apis","an instance of Array",apis);
  const selection = new Set<Api>();
  for (const [index, api] of apis.entries()) {
    if (typeof api !== "string") invalid("options.apis[" + index + "]","of type string",api);
    if (!supported.some(name => api === name)) {
      throw Object.assign(new TypeError("The property 'options.apis' option " + api + " is not supported"),
        {code:"ERR_INVALID_ARG_VALUE"});
    }
    selection.add(api as Api);
  }
  return selection;
}

function epoch(now:number|Date = 0): number {
  if (typeof now === "number") {
    checkTime(now, "initialTime");
    return now;
  }
  let value:number;
  try { value = dateTime.call(now); }
  catch { return invalid("initialTime","of type number",now); }
  if (!Number.isFinite(value)) throw Object.assign(new TypeError("Invalid date"), {code:"ERR_INVALID_ARG_VALUE"});
  return value;
}

function replace(undo:Restore[], target:object, name:string, value:unknown):void {
  const before = Object.getOwnPropertyDescriptor(target, name);
  const descriptor = before && "value" in before ? {...before, value} :
    {value, configurable:true, writable:true, enumerable:before?.enumerable ?? true};
  Object.defineProperty(target, name, descriptor);
  undo.push(() => {
    if (before) Object.defineProperty(target, name, before);
    else if (!Reflect.deleteProperty(target, name)) throw new TypeError("Cannot restore " + name);
  });
}

function restore(undo:Restore[]):void {
  let failure: {error: unknown}|undefined;
  while (undo.length) {
    try { undo.pop()!(); }
    catch (error) { failure ??= {error}; }
  }
  if (failure) throw failure.error;
}

function install(clock:MockClock, apis:Set<Api>, undo:Restore[]):void {
  const timers:typeof import("node:timers") = require("./timers.cjs");
  for (const api of apis) {
    if (api === "Date") {
      replace(undo, globalThis, api, mockDate(globalThis.Date,clock.now));
    } else if (api === "AbortSignal.timeout") {
      replace(undo, globalThis.AbortSignal, "timeout", timeoutMethod(clock.setTimeout,true));
    } else if (api === "scheduler.wait") {
      replace(undo, timers.promises.scheduler, "wait",
        (delay:number, options?:object) => wait(clock.setTimeout, delay, undefined, options));
    } else {
      const clear = "clear" + api.slice(3);
      const fn = clock[api];
      if (api !== "setInterval") {
        const custom = api === "setImmediate"
          ? (value?:unknown, options?:object) => wait(clock.setImmediate, 0, value, options, true)
          : (delay:number, value?:unknown, options?:object) => wait(clock.setTimeout, delay, value, options);
        Object.defineProperty(fn, promisify.custom, {value:custom, configurable:true});
      }
      // timer-promises.cjs resolves these methods at scheduling time. The
      // same handles therefore own promise cancellation and interval cleanup.
      for (const target of [globalThis,timers]) {
        replace(undo, target, api, fn);
        replace(undo, target, clear, clock.clear);
      }
    }
  }
}

export class MockTimers {
  #clock:MockClock|undefined;
  #changing=false;
  readonly #undo:Restore[] = [];

  enable(options:Options = {}):void {
    if (this.#clock || this.#changing) invalidState("MockTimers is already enabled!");
    this.#changing=true;
    try {
      // Snapshot options once. User getters must not install a second clock
      // in the middle of replacing this tracker's timer providers.
      const config={...options};
      const apis = select(config.apis || supported);
      const clock = new MockClock(epoch(config.now ?? 0));
      for (const api of apis) {
        if (active.has(api)) invalidState(api + " is already being mocked!");
      }
      for (const api of apis) active.add(api);
      this.#undo.push(() => { for (const api of apis) active.delete(api); });
      try {
        install(clock, apis, this.#undo);
        this.#clock = clock;
      } catch (error) {
        try { clock.reset(); } finally { restore(this.#undo); }
        throw error;
      }
    } finally {
      this.#changing=false;
    }
  }

  #enabled():MockClock {
    return this.#clock ?? invalidState("You should enable MockTimers first by calling the .enable function");
  }

  tick(time = 1):void { this.#enabled().tick(time); }
  runAll():void { this.#enabled().runAll(); }
  setTime(time = 0):void {
    checkTime(time);
    this.#enabled().setTime(time);
  }
  reset():void {
    if (!this.#clock) return;
    this.#changing=true;
    const clock=this.#clock;
    this.#clock=undefined;
    try {
      try { clock.reset(); } finally { restore(this.#undo); }
    } finally {
      this.#changing=false;
    }
  }
  [Symbol.dispose]() { this.reset(); }
}
