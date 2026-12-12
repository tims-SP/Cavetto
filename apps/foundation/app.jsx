import { createSignal } from "solid-js";
import { render, flush as solidFlush } from "../../renderers/solid.js";
import { resetScene, flush } from "../../shared/scene.js";

export function start(initial, view) {
  const [state, setState] = createSignal(initial);
  let pending = null;
  const request = (action, data) => { pending = {action, ...data}; };
  globalThis.__cavettoReceive = message => {
    if (message.type === "state") {
      setState(message.value);
      return "null";
    }
    if (message.type !== "drain") throw Error("Invalid message");
    const action = pending;
    pending = null;
    return JSON.stringify(action);
  };
  globalThis.__cavettoTick = () => { solidFlush(); flush(); };
  render(() => view(state, request), resetScene());
  flush();
}

export function Heading(props) {
  return <label fontSize={21} fontWeight="bold" color="#193C35">{props.children}</label>;
}

export function Action(props) {
  return (
    <button id={props.id} onClick={props.onClick} padding={9} radius={7}
      background={props.primary ? "#145E52" : "#E2EDE8"} color={props.primary ? "#FFFFFF" : "#153F37"}>
      <label color={props.primary ? "#FFFFFF" : "#153F37"} fontSize={14}>{props.children}</label>
    </button>
  );
}
