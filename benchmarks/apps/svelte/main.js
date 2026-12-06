import { flushSync, mount } from "svelte";
import renderer from "../../../renderers/svelte.js";
import App from "./App.svelte";
import { flush, resetScene } from "../../../shared/scene.js";

if (typeof globalThis.queueMicrotask !== "function") {
  globalThis.queueMicrotask = (fn) => Promise.resolve().then(fn);
}

const root = resetScene();
mount(App, { target: root, renderer });
flushSync();
flush();
globalThis.__cavettoTick = () => {
  flushSync();
  return flush();
};
