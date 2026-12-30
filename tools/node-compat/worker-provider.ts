// Spec: docs/specs/node-compat.md
// Only the application realm owns the native descriptor and socket tables.
export {environment} from "./thread-main.ts";
export {prepareBindings,restore} from "./thread-net-host.ts";
export {postBindings,service,disconnect,reply} from "./thread-hub.ts";
export {postWorkerMessage,receiveWorkerPort,rpc,startWorker,workerEvents} from "./bridge.cjs";
