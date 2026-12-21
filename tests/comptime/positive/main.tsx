import { results, localShadow } from "./values.ts";
import { BUILD, DATA, CONFIG } from "./constants.macro.ts";
import { square, sum, makeObject } from "./math.macro.ts";
import { render, flush as solidFlush } from "../../../renderers/solid.js";
import { resetScene, flush, snapshot } from "../../../shared/scene.js";
const base = 7;
const uiArray = comptime(() => [1, 2, 3]);
const uiObject = makeObject(uiArray);
const root = resetScene();
function App() {
  return <panel id="comptime-panel">
    <label id="macro-label">{square(base)}</label>
    <label id="inline-label">{comptime(() => Math.pow(3, 3))}</label>
    <label id="array-chain">{sum(uiArray)}</label>
    <label id="object-chain">{comptime(() => uiObject.numbers[1])}</label>
    <label id="cross-array">{sum(DATA)}</label>
    <label id="cross-object">{CONFIG.nested.count}</label>
    <label id="ts-label">{results.scalar}</label>
  </panel>;
}
render(() => <App/>, root);
solidFlush();
const mutations = flush();
Object.assign(globalThis, { __comptimeTest: { results, crossBuild: comptime(() => BUILD), scene: snapshot(), mutations, shadow: localShadow(n => n+1) } });
