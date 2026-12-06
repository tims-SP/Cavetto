import React from "react";
import { flushSyncReact, mountReact } from "../../renderers/react.js";
import App from "./App.jsx";
import { resetScene } from "../../shared/scene.js";
import { runBenchmark } from "../../shared/workload.js";

if (typeof globalThis.queueMicrotask !== "function") {
  globalThis.queueMicrotask = (fn) => Promise.resolve().then(fn);
}

(async () => {
  const root = resetScene();
  globalThis.__cavettoReactFlushSync = flushSyncReact;
  const mounted = mountReact(React.createElement(App), root);
  await runBenchmark("react", async () => {
    await Promise.resolve();
    mounted.flush();
  });
})().catch((e) => {
  console.error("CAVETTO_FATAL:" + (e?.stack || e));
  throw e;
});
