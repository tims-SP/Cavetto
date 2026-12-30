// Spec: docs/specs/node-compat.md
// Only the application realm owns the native descriptor and socket tables.
import {iterations} from "./bridge.cjs";
export {environment} from "./thread-main.ts";
export {prepareBindings,restore} from "./thread-net-host.ts";
export {postBindings,service,disconnect,reply} from "./thread-hub.ts";
export {postWorkerMessage,receiveWorkerPort,rpc,startWorker,workerEvents} from "./bridge.cjs";

export function trackPortRetry(_id:number, drain:()=>void, blocked:boolean) {
  if (blocked) iterations.add(drain);
  else iterations.delete(drain);
}
