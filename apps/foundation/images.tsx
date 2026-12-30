// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createEffect, createMemo, createSignal, flush, For, onCleanup, Show } from "solid-js";
import { start, Heading, Action, theme } from "./app.tsx";
import { Input } from "../../packages/ui-kit/solid/index.js";
import { WorkList } from "./work-list.tsx";
import { imageNameError, ImageTags } from "./image-tags.tsx";
import { mediaTitles } from "./media-titles.ts";
import { MediaFeedback, MediaImport, RecoveryStatus, RemoveItem } from "./media-workspace.tsx";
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
    // A native desktop approval is bound to the visible request. Web owns its
    // own trusted dialog and never sets this field.
    readonly approval?: string;
    readonly openId?: string;
    readonly outcome?: "sent" | "cancelled" | "unconfirmed";
    readonly notice?: "sent" | "full" | "cancelled" | "changed" | "unconfirmed";
    readonly selection?: {
      readonly id: string;
      readonly selectionId: string;
      readonly selectionGeneration: number;
      readonly requestId?: string;
    };
  };
}

const SHARE_TOKEN = /^[A-Za-z0-9_-]{1,256}$/;

function ImageCollections(props: {
  names: readonly string[];
  available: readonly string[];
  removing: boolean;
  context: string;
  onDraft: () => void;
  change: (name: string, member: boolean) => void;
}) {
  const [open, setOpen] = createSignal(false);
  const [draft, setDraft] = createSignal("");
  const name = () => draft().trim();
  const member = () => props.names.includes(name());
  const error = createMemo(() => {
    if (!name()) return draft() ? "Enter a collection name." : "";
    if (member()) return "";
    return imageNameError(name()) || (props.names.length >= 16 ? "An image can belong to at most 16 collections." : "");
  });
  const canAdd = () => !!name() && !member() && !error();
  const [picking, setPicking] = createSignal(false);
  const choices = createMemo(() => props.removing || props.names.length >= 16 ? [] :
    props.available.filter(value => !!value && value === value.trim() && !imageNameError(value) && !props.names.includes(value)));
  let mounted = true;
  onCleanup(() => { mounted = false; });
  function edit(value: string) {
    flush();
    if (!mounted || !open() || value === draft()) return;
    props.onDraft();
    setDraft(value);
  }
  function change(value: string, index?: number) {
    flush();
    if (!mounted || !open()) return;
    if (index === undefined) {
      if (value === draft() && canAdd()) props.change(name(), true);
    } else if (props.names[index] === value) {
      props.change(value, false);
    }
  }
  return (
    <column gap={6} minWidth={0}>
      <Action id="image-collection-edit" compact onClick={() => setOpen(value => !value)}>
        {open() ? "Close collections" : "Edit collections"}
      </Action>
      <Show when={open()}>
        <Input id="image-collection-name" name="Collection name" theme={theme().name} placeholder="Name · Enter to add"
          value={draft()} invalid={!!error()} onInput={edit} onChange={value => change(value)} />
        <Show when={error()}>
          <label id="image-collection-error" role="status" width="full" color={theme().bad} fontSize={13}>{error()}</label>
        </Show>
        <Action id="image-collection-add" compact disabled={!canAdd()}
          onClick={() => change(draft())}>
          Add to collection
        </Action>
        <Show when={choices().length}>
          <Action id="image-collection-existing" compact quiet onClick={() => setPicking(value => !value)}>
            {picking() ? "Close existing collections" : "Add to existing collection"}
          </Action>
          <Show when={picking() && props.context} keyed>
            {context => (
              <WorkList id="image-collection-existing" items={choices()} selected={undefined}
                itemKey={value => value} title={value => value} placeholder="Find an existing collection"
                onPick={(value, index) => {
                  if (!mounted || !open() || !picking() || props.context !== context || choices()[index] !== value) return;
                  setPicking(false);
                  props.change(value, true);
                }} />
            )}
          </Show>
        </Show>
        <For each={props.names}>
          {(name, index) => (
            <Action id={"image-collection-remove-" + index()} compact quiet fullWidth
              onClick={() => change(name, index())}>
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
  function matches(image: ImageItem, group: View) {
    if (image.hidden) return group === "Hidden";
    return group === "Images" || (group === "Favorites" && image.favorite);
  }
  const groupItems = createMemo(() => state().items.filter(entry => matches(entry, view())));
  const collectionNames = createMemo(() => [...new Set(groupItems().flatMap(entry => entry.collections ?? []))].sort());
  const [collection, setCollection] = createSignal<string | undefined>(previous => {
    // Drop a filter when its last member leaves.
    const names = collectionNames();
    return state().canOrganizeCollections && previous && names.includes(previous) ? previous : undefined;
  });
  const [browseCollections, setBrowseCollections] = createSignal(false);
  function collectionItems(name?: string) {
    const group = groupItems();
    return name ? group.filter(entry => entry.collections?.includes(name)) : group;
  }
  const tagNames = createMemo(() => [...new Set(collectionItems(collection())
    .flatMap(entry => entry.tags).filter(value => value?.trim()))].sort());
  const tagScope = createMemo(() => tagNames().length ? JSON.stringify([view(), collection()]) : undefined);
  const [tag, setTag] = createSignal<string | undefined>(previous => {
    const names = tagNames();
    return previous && names.includes(previous) ? previous : undefined;
  });
  const [browseTags, setBrowseTags] = createSignal(() => {
    tagScope();
    return false;
  });
  function filteredItems(name?: string, value?: string) {
    const items = collectionItems(name);
    return value ? items.filter(entry => entry.tags.includes(value)) : items;
  }
  const visible = createMemo(() => filteredItems(collection(), tag()));
  const titles = createMemo(() => mediaTitles(visible()));
  const images = createCursor(visible, image => image.id, () => state().selected, "listed");
  const item = images.item;
  const description = () => {
    const image = item();
    return image && (titles().get(image.id)?.detail ?? image.name);
  };
  const displayedId = createMemo(() => item()?.id);
  const [selectionGeneration, setSelectionGeneration] = createSignal(0);
  // A fresh snapshot may repeat the same conflict. Keep the control only
  // while both the selection and the complete rendering digest still match.
  const copyOffer = createMemo(() => {
    const receipt = state().receipt;
    const id = displayedId();
    if (!id || receipt?.status !== "conflict" || receipt.copyFor !== id ||
        typeof receipt.copyDigest !== "string" || !/^[0-9a-f]{64}$/.test(receipt.copyDigest)) return;
    return selectionGeneration() + ":" + id + ":" + receipt.copyDigest;
  });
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
  let importing: { path: string; ids: string[] } | undefined;
  const files = createImportCursor(() => state().available, () => state().items, () => state().recentImport, path => {
    // A manual choice supersedes a pending reveal. Renumbering candidates
    // in the provider's success snapshot does not.
    if (!importing || path === importing.path) return;
    importing = undefined;
    images.pin();
  });
  function selectImage(target: ImageItem | undefined, legacy = target !== undefined) {
    removal().cancel();
    importing = undefined;
    if (target) images.pin(target);
    else images.follow();
    const id = target?.id;
    // Reselection renews the token.
    const generation = selectionGeneration() + 1;
    setSelectionGeneration(generation);
    if (state().imageSharing) request("images_select", { id: id ?? null, selectionGeneration: generation });
    else if (legacy) request("images_select", { id });
  }
  // Keep the list mounted across selections.
  function ImageAction(props: Parameters<typeof Action>[0] & { onClick: () => void }) {
    return (
      <Show when={displayedId()} keyed>
        {id => {
          let mounted = true;
          onCleanup(() => { mounted = false; });
          return <Action {...props} onClick={() => {
            flush();
            if (mounted && displayedId() === id) props.onClick();
          }} />;
        }}
      </Show>
    );
  }
  const approval = () => {
    const request = shareSelection()?.requestId;
    return request && request === state().imageSharing?.approval ? request : undefined;
  };
  const shareNotice = () => {
    if (!shareSelection()) return;
    switch (state().imageSharing?.notice) {
      case "sent": return "Preview shared. Open Shared images on Board to see the copy.";
      case "full": return "Board already has 32 images. Remove a shared image there to make space.";
      case "cancelled": return "Image sharing cancelled.";
      case "changed": return "This selection changed or expired. Review the preview again.";
      case "unconfirmed": return "Could not confirm sharing. Check Shared images on Board before retrying.";
    }
  };
  const sharedPreview = () => {
    const sharing = state().imageSharing;
    const selection = shareSelection();
    if (selection && !selection.requestId && (sharing?.notice === "sent" || sharing?.outcome === "sent") &&
        typeof sharing.openId === "string" && SHARE_TOKEN.test(sharing.openId)) return sharing.openId;
  };
  function dispatchImageShare(key: string, requestId?: string, confirm = false) {
    flush();
    const selected = shareSelection();
    if (!selected || shareKey() !== key || selected.requestId !== requestId) return;
    const { selectionId, selectionGeneration } = selected;
    if (confirm) {
      if (requestId && approval() === requestId) {
        request("images_confirm_share", { selectionId, selectionGeneration, requestId });
      }
    } else if (requestId === undefined) request("images_share_item", { selectionId, selectionGeneration });
    else request("images_cancel_share", { selectionId, selectionGeneration, requestId });
  }
  const removal = createRemoval(item, id => editTarget(id) && request("images_remove", { id }), files.item);
  function importImage() {
    const path = files.item();
    if (!path) return;
    removal().cancel();
    importing = { path, ids: state().items.map(row => row.id) };
    request("images_import", { path });
  }
  // Ignore unrelated projections.
  createEffect(state, ({ selected, items, receipt, available }) => {
    if (!importing) return;
    const { path, ids } = importing;
    const added = items.some(row => row.id === selected && row.name === path && !ids.includes(row.id));
    if (!added && available?.includes(path) && receipt?.status !== "conflict") return;
    importing = undefined;
    if (!added || receipt) return;
    setView("Images");
    setCollection(undefined);
    setTag(undefined);
    setBrowseCollections(false);
    setBrowseTags(false);
    images.follow();
  });
  function choose(entry: ImageItem, index: number) {
    flush();
    if (visible()[index]?.id !== entry.id) return;
    selectImage(entry);
  }
  function switchView(group: View) {
    flush();
    const current = item();
    const target = current && matches(current, group)
      ? current : state().items.find(entry => matches(entry, group));
    setView(group);
    applyFilter(target);
  }
  function chooseCollection(name: string, index?: number) {
    flush();
    if (!state().canOrganizeCollections) return;
    const clear = index === undefined;
    if (clear ? collection() !== name : !browseCollections() || collectionNames()[index] !== name) return;
    const filter = clear ? undefined : name;
    const value = tag();
    const keep = value && collectionItems(filter).some(entry => entry.tags.includes(value));
    chooseFilters(filter, keep ? value : undefined);
  }
  function chooseFilters(name?: string, value?: string) {
    const items = filteredItems(name, value);
    const target = items.find(entry => entry.id === displayedId())
      ?? items.find(entry => entry.id === state().selected) ?? items[0];
    applyFilter(target, name, value);
  }
  function applyFilter(target: ImageItem | undefined, name?: string, value?: string) {
    setCollection(name);
    setTag(value);
    setBrowseCollections(false);
    setBrowseTags(false);
    selectImage(target, !!target && target.id !== state().selected);
  }
  function move(step: -1 | 1) {
    const target = images.move(step);
    if (target) selectImage(target);
  }
  // Keep editing when a filter clears.
  function editTarget(id = displayedId()) {
    const image = item();
    if (!image || image.id !== id) return;
    removal().cancel();
    importing = undefined;
    images.pin(image);
    return image;
  }
  // A late selection or import cannot replace the image being edited.
  function keepDraft(id: string) {
    editTarget(id);
  }
  function edit(operation: keyof Omit<ImageItem["edits"], "rotation" | "brightness"> |
    "rotate" | "brightness_up" | "brightness_down" | "hidden" | "favorite") {
    const image = editTarget();
    if (!image) return;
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
          <Show when={collection()} keyed>{name => <>
            <label id="image-current-collection" color={theme().muted}>{name}</label>
            <Action id="image-collection-clear" compact quiet onClick={() => chooseCollection(name)}>Clear collection</Action>
          </>}</Show>
        </row>
        <Show when={browseCollections()}>
          <WorkList id="image-collection-list" items={collectionNames()} selected={collection()}
            itemKey={name => name} title={name => name} placeholder="Find a collection" onPick={chooseCollection} />
        </Show>
      </Show>
      <Show when={tagScope()} keyed>
        {scope => {
          let mounted = true;
          onCleanup(() => { mounted = false; });
          function currentScope() {
            flush();
            return mounted && tagScope() === scope;
          }
          function chooseTag(value: string, index: number) {
            if (currentScope() && browseTags() && tagNames()[index] === value) chooseFilters(collection(), value);
          }
          return <>
            <row gap={6} flexWrap={true} align="center">
              <Action id="image-filter-tags" compact onClick={() => {
                if (currentScope()) setBrowseTags(value => !value);
              }}>
                {browseTags() ? "Close tag list" : "Filter by tag"}
              </Action>
              <Show when={tag()} keyed>{value => {
                let active = true;
                onCleanup(() => { active = false; });
                function clearTag(all = false) {
                  if (!currentScope() || !active || tag() !== value) return;
                  if (all && (!collection() || !state().canOrganizeCollections)) return;
                  chooseFilters(all ? undefined : collection());
                }
                return <>
                  <label id="image-current-tag" color={theme().muted}>{value}</label>
                  <Action id="image-filter-tag-clear" compact quiet onClick={() => clearTag()}>Clear tag</Action>
                  <Show when={collection()}>
                    <Action id="image-filters-clear" compact quiet onClick={() => clearTag(true)}>Clear collection and tag</Action>
                  </Show>
                </>;
              }}</Show>
            </row>
            <Show when={browseTags()}>
              <WorkList id="image-filter-tag-list" items={tagNames()} selected={tag()}
                itemKey={value => value} title={value => value} placeholder="Find a tag"
                onPick={chooseTag} />
            </Show>
          </>;
        }}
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
              <label id="image-name" fontWeight="semibold" fontSize={19} color={theme().ink}>{description()}</label>
              <ImageAction id="image-export" primary onClick={() => request("images_export", { id: item()?.id })}>Export PNG</ImageAction>
              <Show when={shareKey()} keyed>{key => (
                <Show when={shareSelection()?.requestId} keyed fallback={
                  <Action id={"image-share-board-" + key} compact
                    onClick={() => dispatchImageShare(key)}>Share to Board…</Action>
                }>{requestId => (
                  <Action id={"image-share-board-cancel-" + key + "-" + requestId} compact
                    onClick={() => dispatchImageShare(key, requestId)}>Cancel share</Action>
                )}</Show>
              )}</Show>
              <Show when={copyOffer()} keyed>{offer => (
                <ImageAction id="image-export-copy" compact onClick={() => {
                  if (copyOffer() === offer) request("images_export", { id: displayedId(), copy: true });
                }}>
                  Save a copy
                </ImageAction>
              )}</Show>
            </row>
            <Show when={shareKey()} keyed>{key => (
              <Show when={approval()} keyed>{requestId => (
                <column gap={6} minWidth={0}>
                  <label id="image-share-review" width="full" color={theme().ink}>
                    Share this preview once? Board keeps a private PNG copy up to 256 pixels on its longest side. The original and file name stay private.
                  </label>
                  <Action id={"image-share-board-confirm-" + key + "-" + requestId} compact primary
                    onClick={() => dispatchImageShare(key, requestId, true)}>Share preview once</Action>
                </column>
              )}</Show>
            )}</Show>
            <Show when={shareNotice()}>
              <label id="image-share-notice" width="full" role="status" color={theme().ink}>{shareNotice()}</label>
            </Show>
            <Show when={sharedPreview()} keyed>{id => (
              <Action id={"image-open-board-" + id} compact onClick={() => {
                flush();
                if (sharedPreview() === id) request("images_open_shared", { id });
              }}>Open shared image on Board</Action>
            )}</Show>
            <column background="#08080A" radius={12} minWidth={0} width="full" minHeight={248}
              align="center" justify="center" overflow="hidden">
              <Show when={item()?.preview} fallback={
                <ImageAction id="image-select" onClick={() => selectImage(item())}>Load preview</ImageAction>
              }>
                <image id="image-preview" src={item()?.preview} alt={item()?.name} width="full" height={264} fit="contain" />
              </Show>
            </column>
            <row align="center" justify="between" flexWrap={true} gap={6}>
              <Show when={images.count() > 1}>
                <ImageAction id="image-prev" compact onClick={() => move(-1)}>Previous image</ImageAction>
              </Show>
              <label id="image-meta" fontSize={13} color={theme().muted}>{item()?.meta}</label>
              <Show when={images.count() > 1}>
                <ImageAction id="image-next" compact onClick={() => move(1)}>Next image</ImageAction>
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
                <ImageAction id="image-darker" compact onClick={() => edit("brightness_down")}>Darker</ImageAction>
              </Show>
              <Show when={(item()?.edits.brightness ?? 0) < 90}>
                <ImageAction id="image-brighter" compact onClick={() => edit("brightness_up")}>Brighter</ImageAction>
              </Show>
            </row>
            <row flexWrap={true} gap={6}>
              <ImageAction id="image-rotate" onClick={() => edit("rotate")}>Rotate</ImageAction>
              <ImageAction id="image-mirror" onClick={() => edit("mirror")}>{item()?.edits.mirror ? "Undo mirror" : "Mirror"}</ImageAction>
              <ImageAction id="image-mono" onClick={() => edit("monochrome")}>{item()?.edits.monochrome ? "Color" : "Mono"}</ImageAction>
              <ImageAction id="image-square" onClick={() => edit("square")}>{item()?.edits.square ? "Full image" : "Square"}</ImageAction>
            </row>
            <panel height={1} width="full" background={theme().line} />
            <row flexWrap={true} gap={6}>
              <ImageAction id="image-favorite" compact onClick={() => edit("favorite")}>{item()?.favorite ? "Unfavorite" : "Favorite"}</ImageAction>
              <ImageAction id="image-hidden" compact onClick={() => edit("hidden")}>{item()?.hidden ? "Unhide" : "Hide"}</ImageAction>
            </row>
            <Show when={item()?.id} keyed>
              {id => (
                <ImageTags tags={item()?.tags ?? []} removing={removal().pending()}
                  onDraft={() => keepDraft(id)}
                  addTag={tag => editTarget(id) && request("images_add_tag", { id, tag })}
                  removeTag={tag => editTarget(id) && request("images_tag", { id, tag })} />
              )}
            </Show>
            <Show when={state().canOrganizeCollections && item()?.id} keyed>
              {id => (
                <ImageCollections names={item()?.collections ?? []} available={collectionNames()}
                  removing={removal().pending()} context={JSON.stringify([view(), collection(), tag()])}
                  onDraft={() => keepDraft(id)}
                  change={(collection, member) => editTarget(id)
                    && request("images_collection", { id, collection, member })} />
              )}
            </Show>
            <RemoveItem id="image" removal={removal} label="Remove image"
              warning={"Remove edits and library copy of " + description() + "? The original in Home stays."} />
            <Show when={images.count() > 1}>
              <WorkList id="image" items={visible()} selected={item()} itemKey={entry => entry.id}
                title={(entry: ImageItem) => titles().get(entry.id)?.search ?? entry.name}
                rowLabel={entry => titles().get(entry.id)?.row ?? entry.name}
                keywords={(entry: ImageItem) => [entry.meta ?? "", ...entry.tags, ...(entry.collections ?? [])]}
                placeholder="Filename, metadata, tag or collection" onPick={choose} />
            </Show>
          </column>
        </row>
      </Show>
      <Show when={recovery()} fallback={<MediaFeedback id="image" status={state().status} receipt={state().receipt} />}>
        {result => (
          <column gap={6} minWidth={0}>
            <RecoveryStatus id="image" status={state().status} />
            <label id="image-receipt" value={JSON.stringify(result())} color={theme().ink}>
              {result().file + " · " + result().bytes + " B"}
            </label>
          </column>
        )}
      </Show>
    </column>
  );
}, { images_share_protocol: () => ({ version: 1, review: true }) });
