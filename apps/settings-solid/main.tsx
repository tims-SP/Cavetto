import { render, flush as solidFlush } from "../../renderers/solid.js";
import { flush, resetScene } from "../../shared/scene.js";
import App from "./App.tsx";

const root = resetScene();
render(App, root);
flush();

declare global {
  var __cavettoTick: (() => unknown) | undefined;
}

globalThis.__cavettoTick = () => {
  solidFlush();
  return flush();
};
