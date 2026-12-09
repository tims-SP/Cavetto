import { render, flush as solidFlush } from "../../renderers/solid.js";
import { flush, resetScene } from "../../shared/scene.js";
import App from "./App.jsx";

const root = resetScene();
render(App, root);
flush();

globalThis.__cavettoTick = () => {
  solidFlush();
  return flush();
};
