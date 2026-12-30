// Spec: docs/specs/node-compat.md
export {Worker,type ResourceLimits} from "./worker-instance.ts";
export {BroadcastChannel} from "./broadcast.ts";
export {MessageChannel,MessagePort,receiveMessageOnPort} from "./message-port.ts";
export {locks} from "./web-locks.ts";
export {postMessageToThread} from "./thread-services.ts";
export {markAsUncloneable,markAsUntransferable,isMarkedAsUntransferable} from "./clone-policy";
export {
  getEnvironmentData, setEnvironmentData, isMainThread, isInternalThread,
  threadId, threadName, workerData, resourceLimits, parentPort,
} from "./thread-main.ts";
export {SHARE_ENV} from "./process-env.ts";
