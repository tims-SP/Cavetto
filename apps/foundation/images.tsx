// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, Show } from "solid-js";
import { start, Heading, Action } from "./app.tsx";
import { createCursor, createImportCursor, createRemoval, receiptText } from "./media-selection.ts";

interface ImageItem {
  id: string;
  name: string;
  meta: string;
  preview?: string | null;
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
  const [showHidden, setShowHidden] = createSignal(false);
  const files = createImportCursor(() => state().available, () => state().items);
  const visible = createMemo(() => state().items.filter(entry => entry.hidden === showHidden()));
  const images = createCursor(visible, image => image.id, () => state().selected);
  const item = images.item;
  const removal = createRemoval(item, id => request("images_remove", { id }));
  function importImage() {
    const path = files.item();
    if (!path) return;
    removal.cancel();
    setShowHidden(false);
    images.follow();
    request("images_import", { path });
  }
  function switchView() {
    const hidden = !showHidden();
    const target = state().items.find(entry => entry.hidden === hidden);
    removal.cancel();
    images.follow();
    setShowHidden(hidden);
    if (target && target.id !== state().selected) request("images_select", { id: target.id });
  }
  function move(step: -1 | 1) {
    removal.cancel();
    const target = images.move(step);
    if (target) request("images_select", { id: target.id });
  }
  function edit(operation: keyof Omit<ImageItem["edits"], "rotation" | "brightness"> |
    "rotate" | "brightness_up" | "brightness_down" | "hidden" | "favorite") {
    const image = item();
    if (!image) return;
    removal.cancel();
    request("images_edit", { id: image.id, edit: operation });
  }
  return (
    <column id="images" gap={8} minWidth={0}>
      <Heading>Image library</Heading>
      <label id="image-candidate" color="#5C6F6B">{files.item() ??
        (state().available?.length ? "All available images imported." : "Place an image in the library to import.")}</label>
      <row flexWrap={true} gap={8}>
        <Show when={files.item()}>
          <Action id="image-import" primary onClick={importImage}>Import image</Action>
        </Show>
        <Show when={files.count() > 1}>
          <Action id="image-file-prev" onClick={() => files.move(-1)}>Previous file</Action>
          <Action id="image-file-next" onClick={() => files.move(1)}>Next file</Action>
        </Show>
      </row>
      <label id="image-count" color="#46655F">{(showHidden() ? "Hidden" : "Images") + " · " + images.count()}</label>
      <row flexWrap={true} gap={8}>
        <Show when={showHidden() || state().items.some(image => image.hidden)}>
          <Action id="image-hidden-library" onClick={switchView}>
            {showHidden() ? "Back to library" : "Hidden images"}
          </Action>
        </Show>
        <Show when={images.count() > 1}>
          <Action id="image-prev" onClick={() => move(-1)}>Previous image</Action>
          <Action id="image-next" onClick={() => move(1)}>Next image</Action>
        </Show>
      </row>
      <Show when={item()} fallback={<label color="#536B66">No images in this view.</label>}>
        <label id="image-name" fontSize={18} color="#163F36">{item()?.name}</label>
        <Show when={item()?.preview}>
          <image id="image-preview" src={item()?.preview} alt={item()?.name} width={240} height={180} fit="contain" />
        </Show>
        <Show when={!item()?.preview}>
          <Action id="image-select" onClick={() => request("images_select", { id: item()?.id })}>Load preview</Action>
        </Show>
        <label id="image-meta" color="#46655F">{item()?.meta}</label>
        <label id="image-labels" color="#46655F">{item()?.labels}</label>
        <row flexWrap={true} align="center" gap={8}>
          <label id="image-brightness" color="#46655F">{"Brightness · " + (item()?.edits.brightness ?? 0)}</label>
          <Show when={(item()?.edits.brightness ?? 0) > -90}>
            <Action id="image-darker" onClick={() => edit("brightness_down")}>Darker</Action>
          </Show>
          <Show when={(item()?.edits.brightness ?? 0) < 90}>
            <Action id="image-brighter" onClick={() => edit("brightness_up")}>Brighter</Action>
          </Show>
          <Action id="image-hidden" onClick={() => edit("hidden")}>{item()?.hidden ? "Unhide" : "Hide"}</Action>
        </row>
        <row flexWrap={true} gap={8}>
          <Action id="image-rotate" onClick={() => edit("rotate")}>Rotate</Action>
          <Action id="image-mirror" onClick={() => edit("mirror")}>{item()?.edits.mirror ? "Undo mirror" : "Mirror"}</Action>
          <Action id="image-mono" onClick={() => edit("monochrome")}>{item()?.edits.monochrome ? "Color" : "Mono"}</Action>
          <Action id="image-square" onClick={() => edit("square")}>{item()?.edits.square ? "Full image" : "Square"}</Action>
          <Action id="image-favorite" onClick={() => edit("favorite")}>{item()?.favorite ? "Unfavorite" : "Favorite"}</Action>
          <Action id="image-tag" onClick={() => request("images_tag", { id: item()?.id, tag: "picked" })}>
            {item()?.tags.includes("picked") ? "Remove picked tag" : "Tag as picked"}
          </Action>
          <Action id="image-export" primary onClick={() => request("images_export", { id: item()?.id })}>Export PNG</Action>
          <Show when={!removal.pending()}>
            <Action id="image-remove" onClick={removal.ask}>Remove image</Action>
          </Show>
        </row>
        <Show when={removal.pending()}>
          <label color="#784133">{"Remove edits and library copy of " + item()?.name + "? The original in Home stays."}</label>
          <row flexWrap={true} gap={8}>
            <Action id="image-remove-cancel" onClick={removal.cancel}>Cancel</Action>
            <Action id="image-remove-confirm" onClick={removal.confirm}>Confirm removal</Action>
          </row>
        </Show>
      </Show>
      <label id="image-status" color="#30564F">{state().status || "Ready"}</label>
      <Show when={state().receipt}>
        <label id="image-receipt" value={JSON.stringify(state().receipt)} color="#145E52">{receiptText(state().receipt)}</label>
      </Show>
    </column>
  );
});
