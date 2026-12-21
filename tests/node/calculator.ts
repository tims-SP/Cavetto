import {isMainThread, parentPort, workerData} from "node:worker_threads";
if (isMainThread || "cavettoEmit" in globalThis) throw new Error("Worker isolation failed");
parentPort?.once("message", (n: number) => {
  const {shared, copy} = workerData.nested;
  if (workerData.alias !== shared || copy[0] !== workerData.factor ||
      "__cavettoThreadControl" in globalThis) throw new Error("Worker startup data");
  const result = n * workerData.factor;
  Atomics.store(shared, 0, result);
  queueMicrotask(() => parentPort?.postMessage(result));
});
