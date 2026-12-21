// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, Show } from "solid-js";
import { start, Heading, Action, theme } from "./app.tsx";
import { WorkList } from "./work-list.tsx";
import { MediaFeedback, MediaImport, RemoveItem } from "./media-workspace.tsx";
import { createCursor, createImportCursor, createRemoval } from "./media-selection.ts";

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
  recentImport?: string;
  selected?: string | null;
  status?: string;
  receipt?: Record<string, unknown> | null;
}

start<ImageState>({ items: [], available: [], selected: null }, (state, request) => {
  type View = "Images" | "Hidden" | "Favorites";
  const [view, setView] = createSignal<View>("Images");
  const files = createImportCursor(() => state().available, () => state().items, () => state().recentImport);
  function matches(image: ImageItem, group: View) {
    if (image.hidden) return group === "Hidden";
    return group === "Images" || (group === "Favorites" && image.favorite);
  }
  const visible = createMemo(() => state().items.filter(entry => matches(entry, view())));
  const images = createCursor(visible, image => image.id, () => state().selected);
  const item = images.item;
  const removal = createRemoval(item, id => request("images_remove", { id }));
  function importImage() {
    const path = files.item();
    if (!path) return;
    removal.cancel();
    setView("Images");
    images.follow();
    request("images_import", { path });
  }
  function choose(entry: ImageItem) {
    removal.cancel();
    images.pin(entry);
    request("images_select", { id: entry.id });
  }
  function switchView(group: View) {
    const target = state().items.find(entry => matches(entry, group));
    removal.cancel();
    images.follow();
    setView(group);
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
    <column id="images" gap={15} width="full" minWidth={0} flexShrink={0}>
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>Image library</Heading>
        <row align="center" gap={8} flexWrap={true}>
          <label id="image-count" color={theme().muted} fontSize={14}>{view() + " · " + images.count()}</label>
          <Show when={view() === "Favorites" || state().items.some(image => matches(image, "Favorites"))}>
            <Action id="image-favorites" compact onClick={() => switchView(view() === "Favorites" ? "Images" : "Favorites")}>
              {view() === "Favorites" ? "All images" : "Favorites"}
            </Action>
          </Show>
          <Show when={view() === "Hidden" || state().items.some(image => image.hidden)}>
            <Action id="image-hidden-library" compact onClick={() => switchView(view() === "Hidden" ? "Images" : "Hidden")}>
              {view() === "Hidden" ? "Back to library" : "Hidden images"}
            </Action>
          </Show>
        </row>
      </row>
      <MediaImport id="image" candidates={files} available={!!state().available?.length} onImport={importImage} />
      <panel height={1} width="full" background={theme().line} />
      <Show when={item()} fallback={
        <label id="image-empty" color={theme().muted}>
          {view() === "Images" ? "No images in this view." : view() === "Favorites" ? "No favorites yet." : "No hidden images."}
        </label>
      }>
        <row id="image-desk" gap={18} align="start" minWidth={0} flexWrap={true}>
          <column width={388} flexGrow={4} flexShrink={1} minWidth={236} gap={12}>
            <row width="full" minWidth={0} justify="between" align="center" flexWrap={true} gap={8}>
              <label id="image-name" fontWeight="semibold" fontSize={19} color={theme().ink}>{item()?.name}</label>
              <Action id="image-export" primary onClick={() => request("images_export", { id: item()?.id })}>Export PNG</Action>
            </row>
            <column background="#08080A" radius={12} minWidth={0} width="full" minHeight={248}
              align="center" justify="center" overflow="hidden">
              <Show when={item()?.preview} fallback={
                <Action id="image-select" onClick={() => request("images_select", { id: item()?.id })}>Load preview</Action>
              }>
                <image id="image-preview" src={item()?.preview} alt={item()?.name} width="full" height={264} fit="contain" />
              </Show>
            </column>
            <row align="center" justify="between" flexWrap={true} gap={6}>
              <Show when={images.count() > 1}>
                <Action id="image-prev" compact onClick={() => move(-1)}>Previous image</Action>
              </Show>
              <label id="image-meta" fontSize={13} color={theme().muted}>{item()?.meta}</label>
              <Show when={images.count() > 1}>
                <Action id="image-next" compact onClick={() => move(1)}>Next image</Action>
              </Show>
            </row>
            <Show when={item()?.labels}>
              <label id="image-labels" fontSize={14} color={theme().muted}>{item()?.labels}</label>
            </Show>
          </column>
          <column width={280} flexGrow={1} flexShrink={1} minWidth={214} gap={12}
            padding={14} radius={12} background={theme().group}>
            <Heading level={3}>Adjustments</Heading>
            <row flexWrap={true} align="center" gap={6} justify="between">
              <label id="image-brightness" fontSize={14} color={theme().muted}>
                {"Brightness · " + (item()?.edits.brightness ?? 0)}
              </label>
              <Show when={(item()?.edits.brightness ?? 0) > -90}>
                <Action id="image-darker" compact onClick={() => edit("brightness_down")}>Darker</Action>
              </Show>
              <Show when={(item()?.edits.brightness ?? 0) < 90}>
                <Action id="image-brighter" compact onClick={() => edit("brightness_up")}>Brighter</Action>
              </Show>
            </row>
            <row flexWrap={true} gap={6}>
              <Action id="image-rotate" onClick={() => edit("rotate")}>Rotate</Action>
              <Action id="image-mirror" onClick={() => edit("mirror")}>{item()?.edits.mirror ? "Undo mirror" : "Mirror"}</Action>
              <Action id="image-mono" onClick={() => edit("monochrome")}>{item()?.edits.monochrome ? "Color" : "Mono"}</Action>
              <Action id="image-square" onClick={() => edit("square")}>{item()?.edits.square ? "Full image" : "Square"}</Action>
            </row>
            <panel height={1} width="full" background={theme().line} />
            <row flexWrap={true} gap={6}>
              <Action id="image-favorite" compact onClick={() => edit("favorite")}>{item()?.favorite ? "Unfavorite" : "Favorite"}</Action>
              <Action id="image-hidden" compact onClick={() => edit("hidden")}>{item()?.hidden ? "Unhide" : "Hide"}</Action>
              <Action id="image-tag" compact onClick={() => request("images_tag", { id: item()?.id, tag: "picked" })}>
                {item()?.tags.includes("picked") ? "Remove picked tag" : "Tag as picked"}
              </Action>
            </row>
            <RemoveItem id="image" removal={removal} label="Remove image"
              warning={"Remove edits and library copy of " + item()?.name + "? The original in Home stays."} />
            <Show when={images.count() > 1}>
              <WorkList id="image" items={visible()} selected={item()}
                title={(entry: ImageItem) => entry.name} keywords={(entry: ImageItem) => entry.tags}
                placeholder="Filename or tag" onPick={choose} />
            </Show>
          </column>
        </row>
      </Show>
      <MediaFeedback id="image" status={state().status} receipt={state().receipt} />
    </column>
  );
});
