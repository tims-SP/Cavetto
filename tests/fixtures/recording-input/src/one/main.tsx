import { createSignal } from "solid-js";
import { Button } from "@cavetto/sdk/ui";
export function First() {
  const [count, setCount] = createSignal(0);
  return <Button id="one-source" label={"First " + count()} onClick={() => setCount(value => value + 1)} />;
}
