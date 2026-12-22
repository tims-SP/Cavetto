import { DataTable } from "../../../packages/ui-kit/solid/index.js";
import { start } from "../../../apps/foundation/app.tsx";
import { snapshot } from "../../../shared/scene.js";

declare global { var __uikScene: (() => string) | undefined; }
globalThis.__uikScene=()=>JSON.stringify(snapshot());
start({rows:[{id:0,name:"Zero"},{id:"next",name:"Next"}],selected:0},(state,request)=>(
  <DataTable id="records" rows={state().rows} columns={[{key:"name",header:"Name"}]}
    selectedRowId={state().selected} onRowSelect={id=>request("select",{id})}
    onSort={key=>request("sort",{key})}/>
));
