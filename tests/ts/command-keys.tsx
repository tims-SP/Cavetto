// Reusable Rune fixture: build with run-command-keys.ts, then open the bundle
// with cavetto-dev-host --framework uikit --bundle dist/command-keys.debug.js.
import { createSignal } from "solid-js";
import { mount } from "../../packages/cavetto-sdk/src/index.ts";
import { Button, Command, Input, Sheet } from "../../packages/ui-kit/solid/index.js";

mount(() => {
  const [open, setOpen] = createSignal(false);
  const [result, setResult] = createSignal("No selection");
  function choose(label: string) { setResult(label); setOpen(false); }
  return <column width="full" height="full" padding={8}>
    <Input id="ordinary-input" placeholder="Ordinary input" />
    <Button id="command-trigger" onClick={() => setOpen(true)}>Search commands</Button>
    <label id="command-result">{result()}</label>
    <Sheet id="command-panel" name="Search commands" anchorRef="command-trigger" open={open()} onOpenChange={setOpen}>
      <Command id="commands" autoFocus onCancel={() => setOpen(false)} items={[
        { label: "Alpha", onSelect: () => choose("Alpha") },
        { label: "Beta", onSelect: () => choose("Beta") },
        { label: "Bravo", onSelect: () => choose("Bravo") },
      ]} />
    </Sheet>
  </column>;
});
