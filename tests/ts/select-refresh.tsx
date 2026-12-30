// Native Rune keyboard test. From the repository root run
// node --experimental-strip-types tests/ts/run-select-refresh.ts
// cavetto-dev-host --framework uikit --bundle dist/select-refresh.debug.js
// Tab, Enter, End refreshes the rows. Focus must stay on Updated C, with B
// still checked. Enter commits C once. Reopen, Home, Escape, Tab moves to Next.
import { createSignal } from "solid-js";
import { mount } from "../../packages/cavetto-sdk/src/index.ts";
import { Button, Select } from "../../packages/ui-kit/solid/index.js";

mount(() => {
  const [updated, setUpdated] = createSignal(false);
  const [selection, setSelection] = createSignal("B");
  const [commits, setCommits] = createSignal(0);
  const options = () => ["A", "B", "C", "D"].map(value => ({
    value, label: (updated() ? "Updated " : "Original ") + value, disabled: value === "D",
  }));
  return (
    <column id="panel" width="full" height="full" padding={16} gap={8} background="#1c1d1b"
      onFocus={(event: { target: { attrs: { id?: string } } }) => {
        if (event.target.attrs.id === "choice-option-C") setUpdated(true);
      }}>
      <label color="#ffffff">{"Selection " + selection() + " / commits " + commits()}</label>
      <Select id="choice" options={options()} value={selection()} onValueChange={value => {
        setSelection(value);
        setCommits(n => n + 1);
      }} />
      <Button id="next">Next</Button>
    </column>
  );
});
