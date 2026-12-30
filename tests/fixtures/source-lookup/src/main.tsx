import { createSignal, Show } from "solid-js";
import { mount } from "@cavetto/sdk";
import { Button } from "@cavetto/sdk/ui";
import { First } from "./one/main";
import { Second } from "./two/main";
function App() {
  const [visible, setVisible] = createSignal(true);
  return <column id="source-fixture" padding={20} gap={12}>
    <Button id="toggle-first" label="Toggle first" onClick={() => setVisible(value => !value)} />
    <Show when={visible()}><First /></Show>
    <Second />
  </column>;
}
mount(App);
