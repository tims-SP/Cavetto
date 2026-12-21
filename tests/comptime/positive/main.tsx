import { results, localShadow } from "./values.ts";
import { square } from "./math.macro.ts";
import { render, flush as solidFlush } from "../../../renderers/solid.js";
import { resetScene, flush, snapshot } from "../../../shared/scene.js";
const base = 7;
const root = resetScene();
function App() {
  return <panel id="comptime-panel">
    <label id="macro-label">{square(base)}</label>
    <label id="inline-label">{comptime(() => Math.pow(3, 3))}</label>
    <label id="ts-label">{results.scalar}</label>
  </panel>;
}
render(() => <App/>, root);
solidFlush();
const mutations = flush();
Object.assign(globalThis, { __comptimeTest: { results, scene: snapshot(), mutations, shadow: localShadow(n => n+1) } });
