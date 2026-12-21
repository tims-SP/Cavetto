// Native Rune fixture. From the repository root after npm ci, run
// node --input-type=module -e 'import {buildApplication} from "./tools/app-build.mjs"; await buildApplication({entry:"tests/ts/menu-edge.tsx",output:"dist/menu-edge.debug.js",artifactId:"menu-edge",framework:"uikit",profile:"debug"})'
// cavetto-dev-host --framework uikit --bundle dist/menu-edge.debug.js
// Open the bottom-right trigger. The menu must fit above it. Type m then o
// to focus Move without selecting it. Escape cancels. Enter reopens.
import { createSignal } from "solid-js";
import { mount } from "../../packages/cavetto-sdk/src/index.ts";
import { Button, DropdownMenu } from "../../packages/ui-kit/solid/index.js";

mount(() => {
  const [open, setOpen] = createSignal(false);
  const [selection, setSelection] = createSignal("No selection");
  return (
    <column width="full" height="full" padding={8} background="#1c1d1b">
      <label id="result" color="#ffffff">{selection()}</label>
      <column flex={1} />
      <row width="full">
        <column flex={1} />
        <Button id="actions" expanded={open()} onClick={() => setOpen(true)}>Actions</Button>
      </row>
      <DropdownMenu id="menu" anchorRef="actions" open={open()} onOpenChange={setOpen}
        items={[
          { id: "inspect", label: "Select Inspect", onSelect: () => setSelection("Inspect") },
          { id: "missing", label: "Select Missing", disabled: true },
          { id: "measure", label: "Select Measure", onSelect: () => setSelection("Measure") },
          { id: "move", label: "Select Move", onSelect: () => setSelection("Move") },
        ]} />
    </column>
  );
});
