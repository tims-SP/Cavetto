// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, flush, For, Show } from "solid-js";
import { start, Heading, Action, theme } from "./app.tsx";
import { Input } from "../../packages/ui-kit/solid/index.js";
import { WorkList } from "./work-list.tsx";
import { MediaFeedback, MediaImport, RemoveItem } from "./media-workspace.tsx";
import { createCursor, createImportCursor, createRemoval, publicMediaReceipt } from "./media-selection.ts";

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
  collections?: string[];
  labels: string;
}

interface ImageState {
  items: ImageItem[];
  available?: string[];
  recentImport?: string;
  selected?: string | null;
  status?: string;
  cameraAvailable?: boolean;
  canOrganizeCollections?: boolean;
  // Emitted only by the Android host for its exact legacy Images installation.
  cameraUpdate?: "available" | "confirm" | null;
  receipt?: Record<string, unknown> | null;
  readonly imageSharing?: {
    readonly selection?: {
      readonly id: string;
      readonly selectionId: string;
      readonly selectionGeneration: number;
      readonly requestId?: string;
    };
  };
}

const SHARE_TOKEN = /^[A-Za-z0-9_-]{1,256}$/;

function tagError(tag: string, tags: readonly string[]) {
  if (tags.length >= 16) return "Remove a tag before adding another.";
  if (!tag) return "";
  if (tags.includes(tag)) return "This tag is already on the image.";
  if (/[\p{Cc}\p{Cs}]/u.test(tag)) return "Use text without control characters.";
  // The standalone VM does not require a global TextEncoder.
  let bytes = 0;
  for (const character of tag) {
    const code = character.codePointAt(0) ?? 0;
    bytes += code <= 0x7f ? 1 : code <= 0x7ff ? 2 : code <= 0xffff ? 3 : 4;
    if (bytes > 32) return "Use at most 32 UTF-8 bytes.";
  }
  return "";
}

function ImageTags(props: { tags: readonly string[]; toggle: (tag: string) => void }) {
  type Editor = { draft: string; pending?: string };
  // This editor is keyed by image. Only a published tag confirms the toggle.
  const [editor, setEditor] = createSignal<Editor | undefined>(previous => {
    const tags = props.tags;
    if (!previous?.pending) return previous;
    return tags.includes(previous.pending) ? undefined : { draft: previous.draft };
  });
  const draft = () => editor()?.draft ?? "";
  const tag = () => draft().trim();
  const error = createMemo(() => tagError(tag(), props.tags));
  const picked = () => props.tags.includes("picked");
  const canAdd = () => !editor()?.pending && !!tag() && !error();
  function add() {
    if (!canAdd()) return;
    const pending = tag();
    setEditor({ draft: draft(), pending });
    props.toggle(pending);
  }
  return (
    <column gap={6} minWidth={0}>
      <row gap={6} flexWrap={true}>
        <Action id="image-tag" compact disabled={!picked() && props.tags.length >= 16}
          onClick={() => props.toggle("picked")}>
          {picked() ? "Remove picked tag" : "Tag as picked"}
        </Action>
        <Show when={!editor()}>
          <Action id="image-tags" compact onClick={() => setEditor({ draft: "" })}>Edit tags</Action>
        </Show>
      </row>
      <Show when={!!editor()}>
        <Input id="image-tag-input" name="New image tag" theme={theme().name} placeholder="New tag"
          value={draft()} invalid={!!error()} onInput={value => setEditor({ draft: value })} />
        <Show when={error()}>
          <label id="image-tag-error" role="status" color={theme().bad} fontSize={13}>{error()}</label>
        </Show>
        <row gap={6} flexWrap={true}>
          <Action id="image-tag-add" compact primary disabled={!canAdd()} onClick={add}>Add tag</Action>
          <Action id="image-tag-cancel" compact quiet onClick={() => setEditor(undefined)}>Cancel</Action>
        </row>
        <For each={props.tags}>
          {(name, index) => (
            <Action id={"image-tag-remove-" + index()} compact quiet fullWidth
              onClick={() => props.tags.includes(name) && props.toggle(name)}>
              {"Remove · " + name}
            </Action>
          )}
        </For>
      </Show>
    </column>
  );
}

function ImageCollections(props: {
  names: readonly string[];
  change: (name: string, member: boolean) => void;
}) {
  const [open, setOpen] = createSignal(false);
  const [draft, setDraft] = createSignal("");
  const name = () => draft().trim();
  const canAdd = () => !!name() && !props.names.includes(name()) && props.names.length < 16;
  return (
    <column gap={6} minWidth={0}>
      <Action id="image-collection-edit" compact onClick={() => setOpen(value => !value)}>
        {open() ? "Close collections" : "Edit collections"}
      </Action>
      <Show when={open()}>
        <Input id="image-collection-name" name="Collection name" theme={theme().name} placeholder="Collection name"
          value={draft()} onInput={value => setDraft(value)} />
        <Action id="image-collection-add" compact disabled={!canAdd()}
          onClick={() => { if (canAdd()) props.change(name(), true); }}>
          Add to collection
        </Action>
        <For each={props.names}>
          {(name, index) => (
            <Action id={"image-collection-remove-" + index()} compact quiet fullWidth
              onClick={() => { if (props.names.includes(name)) props.change(name, false); }}>
              {"Remove from " + name}
            </Action>
          )}
        </For>
      </Show>
    </column>
  );
}

start<ImageState>({ items: [], available: [], selected: null }, (state, request) => {
  type View = "Images" | "Hidden" | "Favorites";
  const recovery = createMemo(() => {
    const receipt = state().receipt;
    if (receipt?.status !== "recovered") return;
    const { file, bytes, sha256, warning } = publicMediaReceipt(receipt);
    if (typeof file !== "string" || !file.startsWith("Documents/images/") ||
        typeof bytes !== "number" || !bytes || !sha256 || warning !== "index_update_failed") return;
    return { status: "recovered", file, bytes, sha256, warning };
  });
  const [view, setView] = createSignal<View>("Images");
  const files = createImportCursor(() => state().available, () => state().items, () => state().recentImport);
  function matches(image: ImageItem, group: View) {
    if (image.hidden) return group === "Hidden";
    return group === "Images" || (group === "Favorites" && image.favorite);
  }
  const groupItems = createMemo(() => state().items.filter(entry => matches(entry, view())));
  const collectionNames = createMemo(() => [...new Set(groupItems().flatMap(entry => entry.collections ?? []))].sort());
  const [collection, setCollection] = createSignal<string | undefined>(previous => {
    // Track membership even before the first manual choice so the last removal clears the filter.
    const names = collectionNames();
    return previous && names.includes(previous) ? previous : undefined;
  });
  const [browseCollections, setBrowseCollections] = createSignal(false);
  function collectionItems(name?: string) {
    const group = groupItems();
    return name ? group.filter(entry => entry.collections?.includes(name)) : group;
  }
  const visible = createMemo(() => collectionItems(collection()));
  const duplicateNames = createMemo(() => {
    const seen = new Set<string>();
    const duplicates = new Set<string>();
    for (const { name } of visible()) {
      if (seen.has(name)) duplicates.add(name);
      seen.add(name);
    }
    return duplicates;
  });
  const images = createCursor(visible, image => image.id, () => state().selected);
  const item = images.item;
  // Keep the same controls across thumbnail refreshes, but retire both the
  // listener and its confirmation when the displayed image or candidate changes.
  const displayedId = createMemo(() => item()?.id);
  const [selectionGeneration, setSelectionGeneration] = createSignal(0);
  const shareSelection = createMemo(() => {
    const selected = state().imageSharing?.selection;
    if (selected && selected.id === displayedId() && selected.selectionGeneration === selectionGeneration()
      && typeof selected.selectionId === "string" && SHARE_TOKEN.test(selected.selectionId)
      && (selected.requestId === undefined
        || (typeof selected.requestId === "string" && SHARE_TOKEN.test(selected.requestId)))) return selected;
  });
  const shareKey = createMemo(() => {
    const selected = shareSelection();
    return selected && selected.selectionGeneration + "-" + selected.selectionId;
  });
  function selectImage(target: ImageItem | undefined, legacy = target !== undefined) {
    // Keep actions on the requested image across late replies and changes to the visible group.
    if (target) images.pin(target);
    else images.follow();
    const id = target?.id;
    // Count gestures even when the same image remains visible.
    const generation = selectionGeneration() + 1;
    setSelectionGeneration(generation);
    if (state().imageSharing) request("images_select", { id: id ?? null, selectionGeneration: generation });
    else if (legacy) request("images_select", { id });
  }
  function dispatchImageShare(key: string, requestId?: string) {
    flush();
    const selected = shareSelection();
    if (!selected || shareKey() !== key || selected.requestId !== requestId) return;
    const { selectionId, selectionGeneration } = selected;
    if (requestId === undefined) request("images_share_item", { selectionId, selectionGeneration });
    else request("images_cancel_share", { selectionId, selectionGeneration, requestId });
  }
  const candidate = createMemo(files.item);
  const removal = createMemo(() => {
    const id = displayedId(), path = candidate();
    return createRemoval(
      () => displayedId() === id && candidate() === path ? item() : undefined,
      target => request("images_remove", { id: target }),
    );
  });
  function importImage() {
    const path = files.item();
    if (!path) return;
    removal().cancel();
    setView("Images");
    setCollection(undefined);
    setBrowseCollections(false);
    images.follow();
    request("images_import", { path });
  }
  function choose(entry: ImageItem) {
    removal().cancel();
    selectImage(entry);
  }
  function switchView(group: View) {
    const target = state().items.find(entry => matches(entry, group));
    removal().cancel();
    setView(group);
    setCollection(undefined);
    setBrowseCollections(false);
    selectImage(target, !!target && target.id !== state().selected);
  }
  function selectCollection(name?: string) {
    if (name !== undefined && !collectionNames().includes(name)) return;
    const items = collectionItems(name);
    // A selection can be pinned before the provider publishes its new ID.
    const target = items.find(entry => entry.id === displayedId())
      ?? items.find(entry => entry.id === state().selected) ?? items[0];
    removal().cancel();
    setCollection(name);
    setBrowseCollections(false);
    selectImage(target, !!target && target.id !== state().selected);
  }
  function move(step: -1 | 1) {
    removal().cancel();
    const target = images.move(step);
    if (target) selectImage(target);
  }
  function edit(operation: keyof Omit<ImageItem["edits"], "rotation" | "brightness"> |
    "rotate" | "brightness_up" | "brightness_down" | "hidden" | "favorite") {
    const image = item();
    if (!image) return;
    removal().cancel();
    // Editing the remaining member supersedes a selection outside this collection.
    images.pin(image);
    request("images_edit", { id: image.id, edit: operation });
  }
  return (
    <column id="images" gap={15} width="full" minWidth={0} flexShrink={0}>
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>Image library</Heading>
        <row align="center" gap={8} flexWrap={true}>
          <Show when={state().cameraUpdate === "available"}>
            <Action id="image-camera-update-review" compact onClick={() => request("review_images_camera_update")}>
              Check camera upgrade
            </Action>
          </Show>
          <Show when={state().cameraUpdate === "confirm"}>
            <label>Update Images camera declarations? Your library stays. Camera access needs a separate confirmation.</label>
            <Action id="image-camera-update-confirm" compact onClick={() => request("confirm_images_camera_update")}>
              Update Images
            </Action>
            <Action id="image-camera-update-cancel" compact onClick={() => request("cancel_images_camera_update")}>
              Cancel update
            </Action>
          </Show>
          <Show when={state().cameraAvailable}>
            <Action id="image-camera" compact onClick={() => request("images_capture")}>Take photo</Action>
          </Show>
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
      <Show when={state().canOrganizeCollections && collectionNames().length}>
        <row gap={6} flexWrap={true} align="center">
          <Action id="image-collections" compact onClick={() => setBrowseCollections(value => !value)}>
            {browseCollections() ? "Close collection list" : "Collections"}
          </Action>
          <Show when={collection()}>
            <label id="image-current-collection" color={theme().muted}>{collection()}</label>
            <Action id="image-collection-clear" compact quiet onClick={() => selectCollection()}>Clear collection</Action>
          </Show>
        </row>
        <Show when={browseCollections()}>
          <WorkList id="image-collection-list" items={collectionNames()} selected={collection()}
            title={name => name} placeholder="Find a collection" onPick={selectCollection} />
        </Show>
      </Show>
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
              <Show when={shareKey()} keyed>{key => (
                <Show when={shareSelection()?.requestId} keyed fallback={
                  <Action id={"image-share-board-" + key} compact
                    onClick={() => dispatchImageShare(key)}>Share to Board…</Action>
                }>{requestId => (
                  <Action id={"image-share-board-cancel-" + key + "-" + requestId} compact
                    onClick={() => dispatchImageShare(key, requestId)}>Cancel share</Action>
                )}</Show>
              )}</Show>
              <Show when={state().receipt?.status === "conflict" && state().receipt?.copyFor === item()?.id}>
                <Action id="image-export-copy" compact onClick={() => request("images_export", { id: item()?.id, copy: true })}>
                  Save a copy
                </Action>
              </Show>
            </row>
            <column background="#08080A" radius={12} minWidth={0} width="full" minHeight={248}
              align="center" justify="center" overflow="hidden">
              <Show when={item()?.preview} fallback={
                <Action id="image-select" onClick={() => selectImage(item())}>Load preview</Action>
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
            </row>
            <Show when={!removal().pending() && item()?.id} keyed>
              {id => (
                <ImageTags tags={item()?.tags ?? []}
                  toggle={tag => item()?.id === id && request("images_tag", { id, tag })} />
              )}
            </Show>
            <Show when={state().canOrganizeCollections && item()?.id} keyed>
              {id => (
                <ImageCollections names={item()?.collections ?? []}
                  change={(collection, member) => {
                    if (item()?.id === id) request("images_collection", { id, collection, member });
                  }} />
              )}
            </Show>
            <Show when={removal()} keyed>
              {current => (
                <RemoveItem id="image" removal={current} label="Remove image"
                  warning={"Remove edits and library copy of " + item()?.name + "? The original in Home stays."} />
              )}
            </Show>
            <Show when={images.count() > 1}>
              <WorkList id="image" items={visible()} selected={item()}
                title={(entry: ImageItem) => duplicateNames().has(entry.name) && entry.meta
                  ? entry.meta + " · " + entry.name : entry.name}
                keywords={(entry: ImageItem) => [entry.meta ?? "", ...entry.tags, ...(entry.collections ?? [])]}
                placeholder="Filename, metadata, tag or collection" onPick={choose} />
            </Show>
          </column>
        </row>
      </Show>
      <Show when={recovery()} fallback={<MediaFeedback id="image" status={state().status} receipt={state().receipt} />}>
        {result => (
          <column gap={6} minWidth={0}>
            <label id="image-status" color={theme().muted}>Content verified. Original export unconfirmed.</label>
            <label id="image-receipt" value={JSON.stringify(result())} color={theme().ink}>
              {result().file + " · " + result().bytes + " B"}
            </label>
          </column>
        )}
      </Show>
    </column>
  );
});
