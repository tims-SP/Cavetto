import { Resizable } from "../../../packages/ui-kit/solid/index.js";
import { start } from "../../../apps/foundation/app.tsx";
import { snapshot } from "../../../shared/scene.js";
declare global { var __uikScene: (() => string) | undefined; }
globalThis.__uikScene=()=>JSON.stringify(snapshot());
start<{percent?:number;min?:number;max?:number;readOnly?:boolean}>({percent:50},(state,request)=>(
  <Resizable id="split" percent={state().percent} minPercent={state().min} maxPercent={state().max}
    onPercentChange={state().readOnly ? undefined : value=>request("resize",{value})}
    left={<label>Session details</label>} right={<label>Runtime apps</label>}/>
));
