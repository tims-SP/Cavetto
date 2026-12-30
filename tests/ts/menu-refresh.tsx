// Native Rune fixture. From the repository root after npm ci, run
// node --experimental-strip-types tests/ts/run-menu-refresh.ts
// cavetto-dev-host --framework uikit --bundle dist/menu-refresh.debug.js
// Open Actions, End, Up. Leaving Refresh replaces the data while focus
// moves to Move. Enter must run the refreshed Move action and refocus Actions.
import { createSignal } from "solid-js";
import { mount } from "../../packages/cavetto-sdk/src/index.ts";
import { Button, DropdownMenu } from "../../packages/ui-kit/solid/index.js";

mount(() => {
  const [open, setOpen] = createSignal(false);
  const [revision, setRevision] = createSignal(0);
  const [selection, setSelection] = createSignal("No selection");
  const items = () => {
    const version = revision();
    return ["Inspect", "Move"].map(label => ({
      id: label,
      label: label + " " + version,
      onSelect: () => setSelection(label + " " + version),
    }));
  };
  return (
    <column width="full" height="full" padding={8} background="#1c1d1b">
      <label id="result" color="#ffffff">{selection()}</label>
      <Button id="actions" expanded={open()} onClick={() => setOpen(true)}>Actions</Button>
      <DropdownMenu id="menu" anchorRef="actions" open={open()} onOpenChange={setOpen} items={items()}>
        <Button id="refresh" role="menuitem" onBlur={() => setRevision(v => v + 1)}>Refresh</Button>
      </DropdownMenu>
    </column>
  );
});
