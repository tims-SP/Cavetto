import { createSignal } from "solid-js";
import { mount } from "../../../packages/cavetto-sdk/src/index";
import { InputOTP } from "../../../packages/ui-kit/solid/inputs";
import { snapshot } from "../../../shared/scene.js";

declare global {
  var __otpScene: () => string;
  var __otpChanges: string[];
}
globalThis.__otpScene = () => JSON.stringify(snapshot());
globalThis.__otpChanges = [];
function App() {
  const [value, setValue] = createSignal("");
  return <InputOTP id="otp" value={value()} onChange={next => {
    globalThis.__otpChanges.push(next);
    setValue(next);
  }} />;
}
mount(App);
