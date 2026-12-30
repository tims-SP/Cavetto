// Spec: docs/specs/node-compat.md
import type {EventEmitter} from "node:events";
import {received} from "./argument-errors.ts";
import {kTimeout,setUnrefTimeout} from "./timer-key.ts";

type Timed = EventEmitter & {
  destroyed:boolean;
  timeout?:number;
  [kTimeout]?:ReturnType<typeof setTimeout>|undefined;
};

// This is the Node idle notification. The host independently bounds each
// admitted exchange, even if the application keeps refreshing this timer.
export function setIdleTimeout<T extends Timed>(target:T, ms:number, callback?:()=>void, session?:Timed):T {
  if(target.destroyed) return target;
  target.timeout=ms;
  if(typeof ms!=="number") throw Object.assign(
    TypeError('The "msecs" argument must be of type number. Received '+received(ms)),{code:"ERR_INVALID_ARG_TYPE"});
  if(!Number.isFinite(ms) || ms<0) throw Object.assign(
    RangeError('The value of "msecs" is out of range. It must be a non-negative finite number. Received '+ms),
    {code:"ERR_OUT_OF_RANGE"});
  if(ms>0x7fffffff) {
    process.emitWarning(ms+" does not fit into a 32-bit signed integer.\nTimer duration was truncated to 2147483647.",
      "TimeoutOverflowWarning");
    ms=0x7fffffff;
  }
  clearTimeout(target[kTimeout]);
  target[kTimeout]=undefined;
  if(ms!==0) {
    target[kTimeout]=setUnrefTimeout(()=>{
      if(!target.destroyed) target.emit("timeout");
    },ms);
    session?.[kTimeout]?.refresh();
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
  clearTimeout(target[kTimeout]);
  target[kTimeout]=undefined;
  target.timeout=0;
  target.removeAllListeners("timeout");
}
