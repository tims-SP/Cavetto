import App from "./App.jsx";
import {render,flush as solidFlush} from "../../renderers/solid.js";
import {flush,resetScene} from "../../shared/scene.js";
import {runBenchmark} from "../../shared/workload.js";
globalThis.__cavettoTick=()=>{solidFlush();return flush();};
(async()=>{
 const root=resetScene();
 render(()=><App/>,root);
 await runBenchmark("solid",()=>{solidFlush();return Promise.resolve();});
})().catch(e=>{console.error("CAVETTO_FATAL:"+e.stack);throw e;});
