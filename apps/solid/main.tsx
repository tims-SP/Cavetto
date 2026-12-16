import App from "./App.tsx";
import {render,flush as solidFlush} from "../../renderers/solid.js";
import {flush,resetScene} from "../../shared/scene.js";
import {runBenchmark} from "../../shared/workload.js";

declare global {
  var __cavettoTick: (() => unknown) | undefined;
}

globalThis.__cavettoTick=()=>{solidFlush();return flush();};
(async()=>{
 const root=resetScene();
 render(()=><App/>,root);
 await runBenchmark("solid",()=>{solidFlush();return Promise.resolve();});
})().catch((e: unknown)=>{console.error("CAVETTO_FATAL:"+(e instanceof Error?e.stack:String(e)));throw e;});
