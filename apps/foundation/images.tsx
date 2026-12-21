// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { start, Heading, Action } from "./app.tsx";
import { Show, createSignal } from "solid-js";

interface ImageItem {
  id: string;
  name: string;
  meta: string;
  edits: {
    rotation: number;
    mirror: boolean;
    monochrome: boolean;
    brightness: number;
    square: boolean;
  };
  favorite: boolean;
  hidden: boolean;
  tags: string[];
  labels: string;
}

interface ImageState {
  items: ImageItem[];
  available?: string[];
  selected?: string | null;
  status?: string;
  receipt?: Record<string, unknown> | null;
}

start<ImageState>({ items: [], available: [], selected: null }, (state, request) => {
  const [pos, setPos] = createSignal(0);
  const [showHidden, setShowHidden] = createSignal(false);
  const items = () => state().items.filter(entry => entry.hidden === showHidden());
  const count = () => items().length;
  const item = () => count() ? items()[pos() % count()] : undefined;
  const move = (delta: number) => count() && setPos((pos() + delta + count()) % count());
  const nextImport = () => (state().available || [])[0] || "";
  return (
    <column id="images" gap={8} minWidth={0}>
      <Heading>Image library</Heading>
      <label id="image-count" color="#46655F">{`${showHidden() ? "Hidden" : "Images"} · ${count()}`}</label>
      <label id="image-candidate" color="#5C6F6B">{nextImport() || "Place an image in the library to import."}</label>
      <row flexWrap={true} gap={8}>
        <Action id="image-import" onClick={() => request("images_import", { path: nextImport() })}>Import</Action>
        <Action id="image-hidden-library" onClick={() => { setPos(0); setShowHidden(!showHidden()); }}>
          {showHidden() ? "Back to library" : "Hidden images"}
        </Action>
        <Action id="image-prev" onClick={() => move(-1)}>Previous</Action>
        <Action id="image-next" onClick={() => move(1)}>Next</Action>
      </row>
      <Show when={item()} fallback={<label color="#536B66">No images in this view.</label>}>
        <label id="image-name" fontSize={18} color="#163F36">{item()?.name}</label>
        <label id="image-meta" color="#46655F">{item()?.meta}</label>
        <row flexWrap={true} align="center" gap={8}>
          <label id="image-brightness" color="#46655F">{`Brightness · ${item()?.edits.brightness ?? 0}`}</label>
          <Action id="image-darker" onClick={() => request("images_edit", { id: item()?.id, edit: "brightness_down" })}>Darker</Action>
          <Action id="image-brighter" onClick={() => request("images_edit", { id: item()?.id, edit: "brightness_up" })}>Brighter</Action>
          <Action id="image-hidden" onClick={() => request("images_edit", { id: item()?.id, edit: "hidden" })}>
            {item()?.hidden ? "Unhide" : "Hide"}
          </Action>
        </row>
        <label id="image-labels" color="#46655F">{item()?.labels}</label>
        <row flexWrap={true} gap={8}>
          <Action id="image-select" onClick={() => request("images_select", { id: item()?.id })}>Select</Action>
          <Action id="image-rotate" onClick={() => request("images_edit", { id: item()?.id, edit: "rotate" })}>Rotate</Action>
          <Action id="image-mirror" onClick={() => request("images_edit", { id: item()?.id, edit: "mirror" })}>Mirror</Action>
          <Action id="image-mono" onClick={() => request("images_edit", { id: item()?.id, edit: "monochrome" })}>Mono</Action>
          <Action id="image-square" onClick={() => request("images_edit", { id: item()?.id, edit: "square" })}>Square</Action>
          <Action id="image-favorite" onClick={() => request("images_edit", { id: item()?.id, edit: "favorite" })}>Favorite</Action>
          <Action id="image-tag" onClick={() => request("images_tag", { id: item()?.id, tag: "picked" })}>Tag</Action>
          <Action id="image-export" primary onClick={() => request("images_export", { id: item()?.id })}>Export PNG</Action>
          <Action id="image-remove" onClick={() => request("images_remove", { id: item()?.id })}>Remove</Action>
        </row>
      </Show>
      <label id="image-receipt" value={JSON.stringify(state().receipt)} color="#145E52">
        {state().receipt ? JSON.stringify(state().receipt) : ""}
      </label>
      <label id="image-status" color="#30564F">{state().status || "Ready"}</label>
    </column>
  );
});
