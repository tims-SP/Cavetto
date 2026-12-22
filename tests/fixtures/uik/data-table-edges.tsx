import { DataTable } from "../../../packages/ui-kit/solid/data_content.tsx";
import { start } from "../../../apps/foundation/app.tsx";
import { snapshot } from "../../../shared/scene.js";

declare global { var __uikEdgesScene: (() => string) | undefined; }
interface State {
  rows: { id: string | number; name: string; revision: number }[];
  selected?: string | number | undefined;
  custom?: boolean;
}
const columns = [{key:"name", header:"Name"}];
const customColumns = [{key:"name", header:"Name", render:(row: () => Record<string, unknown>) => (
  <label id="custom-cell">{String(row().name) + " / " + String(row().revision)}</label>
)}];
globalThis.__uikEdgesScene = () => JSON.stringify(snapshot());
start<State>({rows:[{id:0,name:"Zero",revision:1},{id:"next",name:"Next",revision:1}]}, (state,request) => (
  <DataTable id="edges" rows={state().rows} columns={state().custom ? customColumns : columns}
    selectedRowId={state().selected}
    onRowSelect={(id,row) => request("select",{id,row})}/>
));
