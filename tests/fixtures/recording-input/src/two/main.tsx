import { createSignal } from "solid-js";
import { Button } from "@cavetto/sdk/ui";
export function Second() {
  const [count, setCount] = createSignal(0);
  return <Button id="two-source" label={"Second " + count()} onClick={() => setCount(value => value + 1)} />;
}
