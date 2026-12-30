// Spec: docs/specs/node-compat.md
import type {EventEmitter} from "node:events";
import {received} from "./argument-errors.ts";
import {kTimeout,setUnrefTimeout} from "./timer-key.ts";

type Timed = EventEmitter & {
  destroyed:boolean;
  timeout?:number;
  [kTimeout]?:ReturnType<typeof setTimeout>|undefined;
};

// Both clearTimeout and setUnrefTimeout can synchronously run application
// hooks. A new installation supersedes the old one even for the same delay.
// Only final teardown uses null, so setTimeout(0) stays reversible.
const installs=new WeakMap<Timed,symbol|null>();

// This is the Node idle notification. The host independently bounds each
// admitted exchange, even if the application keeps refreshing this timer.
export function setIdleTimeout<T extends Timed>(target:T, ms:number, callback?:()=>void, session?:Timed):T {
  if(target.destroyed || installs.get(target)===null) return target;
  target.timeout=ms;
  if(typeof ms!=="number") throw Object.assign(
    TypeError('The "msecs" argument must be of type number. Received '+received(ms)),{code:"ERR_INVALID_ARG_TYPE"});
  if(!Number.isFinite(ms) || ms<0) throw Object.assign(
    RangeError('The value of "msecs" is out of range. It must be a non-negative finite number. Received '+ms),
    {code:"ERR_OUT_OF_RANGE"});
  const token=Symbol();
  installs.set(target,token);
  const current=()=>!target.destroyed && installs.get(target)===token;
  if(ms>0x7fffffff) {
    process.emitWarning(ms+" does not fit into a 32-bit signed integer.\nTimer duration was truncated to 2147483647.",
      "TimeoutOverflowWarning");
    ms=0x7fffffff;
  }
  if(!current()) return target;
  const previous=target[kTimeout];
  target[kTimeout]=undefined;
  clearTimeout(previous);
  if(!current()) return target;
  if(ms!==0) {
    const next=setUnrefTimeout(()=>{
      if(current()) target.emit("timeout");
    },ms);
    if(!current()) {
      clearTimeout(next);
      return target;
    }
    target[kTimeout]=next;
    session?.[kTimeout]?.refresh();
    if(!current()) return target;
  }
  if(callback!==undefined) {
    if(typeof callback!=="function") throw Object.assign(
      TypeError('The "callback" argument must be of type function. Received '+received(callback)),{code:"ERR_INVALID_ARG_TYPE"});
    if(ms===0) target.removeListener("timeout",callback);
    else target.once("timeout",callback);
  }
  return target;
}

export function clearIdleTimeout(target:Timed) {
  installs.set(target,null);
  const previous=target[kTimeout];
  target[kTimeout]=undefined;
  target.timeout=0;
  clearTimeout(previous);
  target.removeAllListeners("timeout");
}
