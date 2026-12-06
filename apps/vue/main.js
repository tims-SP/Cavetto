import { nextTick } from "vue";
import { createApp } from "../../renderers/vue.js";
import App from "./App.js";
import { resetScene } from "../../shared/scene.js";
import { runBenchmark } from "../../shared/workload.js";

if (typeof globalThis.queueMicrotask !== "function") {
  globalThis.queueMicrotask = (fn) => Promise.resolve().then(fn);
}

(async () => {
  const root = resetScene();
  createApp(App).mount(root);
  await nextTick();
  await runBenchmark("vue", () => nextTick());
})().catch((e) => {
  console.error("CAVETTO_FATAL:" + (e?.stack || e));
  throw e;
});
