// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, For, Show } from "solid-js";
import { start, Heading, Action, theme } from "./app.tsx";
import { Input } from "../../packages/ui-kit/solid/index.js";
import { WorkList } from "./work-list.tsx";
import { MediaFeedback, MediaImport, RemoveItem } from "./media-workspace.tsx";
import { createCursor, createImportCursor, createRemoval } from "./media-selection.ts";
import { registerMessages, t } from "./i18n.ts";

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
  cameraAvailable?: boolean;
  receipt?: Record<string, unknown> | null;
}

function tagError(tag: string, tags: readonly string[]) {
  if (tags.length >= 16) return t("Remove a tag before adding another.");
  if (!tag) return "";
  if (tags.includes(tag)) return t("This tag is already on the image.");
  if (/[\p{Cc}\p{Cs}]/u.test(tag)) return t("Use text without control characters.");
  // The standalone VM does not require a global TextEncoder.
  let bytes = 0;
  for (const character of tag) {
    const code = character.codePointAt(0) ?? 0;
    bytes += code <= 0x7f ? 1 : code <= 0x7ff ? 2 : code <= 0xffff ? 3 : 4;
    if (bytes > 32) return t("Use at most 32 UTF-8 bytes.");
  }
  return "";
}

function ImageTags(props: { tags: readonly string[]; toggle: (tag: string) => void }) {
  const [editing, setEditing] = createSignal(false);
  const [draft, setDraft] = createSignal("");
  const tag = () => draft().trim();
  const error = createMemo(() => tagError(tag(), props.tags));
  const picked = () => props.tags.includes("picked");
  function close() {
    setEditing(false);
    setDraft("");
  }
  function add() {
    if (!tag() || error()) return;
    props.toggle(tag());
    close();
  }
  return (
    <column gap={6} minWidth={0}>
      <row gap={6} flexWrap={true}>
        <Action id="image-tag" compact disabled={!picked() && props.tags.length >= 16}
          onClick={() => props.toggle("picked")}>
          {picked() ? t("Remove picked tag") : t("Tag as picked")}
        </Action>
        <Show when={!editing()}>
          <Action id="image-tags" compact onClick={() => setEditing(true)}>Edit tags</Action>
        </Show>
      </row>
      <Show when={editing()}>
        <Input id="image-tag-input" name={t("New image tag")} theme={theme().name} placeholder={t("New tag")}
          value={draft()} invalid={!!error()} onInput={value => setDraft(value)} />
        <Show when={error()}>
          <label id="image-tag-error" role="status" color={theme().bad} fontSize={13}>{error()}</label>
        </Show>
        <row gap={6} flexWrap={true}>
          <Action id="image-tag-add" compact primary disabled={!tag() || !!error()} onClick={add}>Add tag</Action>
          <Action id="image-tag-cancel" compact quiet onClick={close}>Cancel</Action>
        </row>
        <For each={props.tags}>
          {(name, index) => (
            <Action id={"image-tag-remove-" + index()} compact quiet fullWidth
              onClick={() => props.tags.includes(name) && props.toggle(name)}>
              {t("Remove · {name}", { name })}
            </Action>
          )}
        </For>
      </Show>
    </column>
  );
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
          <Show when={state().cameraAvailable}>
            <Action id="image-camera" compact onClick={() => request("images_capture")}>Take photo</Action>
          </Show>
          <label id="image-count" color={theme().muted} fontSize={14}>
            {t("{view} · {count}", { view: t(view()), count: images.count() })}
          </label>
          <Show when={view() === "Favorites" || state().items.some(image => matches(image, "Favorites"))}>
            <Action id="image-favorites" compact onClick={() => switchView(view() === "Favorites" ? "Images" : "Favorites")}>
              {view() === "Favorites" ? t("All images") : t("Favorites")}
            </Action>
          </Show>
          <Show when={view() === "Hidden" || state().items.some(image => image.hidden)}>
            <Action id="image-hidden-library" compact onClick={() => switchView(view() === "Hidden" ? "Images" : "Hidden")}>
              {view() === "Hidden" ? t("Back to library") : t("Hidden images")}
            </Action>
          </Show>
        </row>
      </row>
      <MediaImport id="image" candidates={files} available={!!state().available?.length} onImport={importImage} />
      <panel height={1} width="full" background={theme().line} />
      <Show when={item()} fallback={
        <label id="image-empty" color={theme().muted}>
          {view() === "Images" ? t("No images in this view.") : view() === "Favorites" ? t("No favorites yet.") : t("No hidden images.")}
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
                {t("Brightness · {value}", { value: item()?.edits.brightness ?? 0 })}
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
              <Action id="image-mirror" onClick={() => edit("mirror")}>{item()?.edits.mirror ? t("Undo mirror") : t("Mirror")}</Action>
              <Action id="image-mono" onClick={() => edit("monochrome")}>{item()?.edits.monochrome ? t("Color") : t("Mono")}</Action>
              <Action id="image-square" onClick={() => edit("square")}>{item()?.edits.square ? t("Full image") : t("Square")}</Action>
            </row>
            <panel height={1} width="full" background={theme().line} />
            <row flexWrap={true} gap={6}>
              <Action id="image-favorite" compact onClick={() => edit("favorite")}>{item()?.favorite ? t("Unfavorite") : t("Favorite")}</Action>
              <Action id="image-hidden" compact onClick={() => edit("hidden")}>{item()?.hidden ? t("Unhide") : t("Hide")}</Action>
            </row>
            <Show when={!removal.pending() && item()?.id} keyed>
              {id => (
                <ImageTags tags={item()?.tags ?? []}
                  toggle={tag => item()?.id === id && request("images_tag", { id, tag })} />
              )}
            </Show>
            <RemoveItem id="image" removal={removal} label={t("Remove image")}
              warning={t("Remove edits and library copy of {name}? The original in Home stays.", { name: item()?.name ?? "" })} />
            <Show when={images.count() > 1}>
              <WorkList id="image" items={visible()} selected={item()}
                title={(entry: ImageItem) => entry.name} keywords={(entry: ImageItem) => entry.tags}
                placeholder={t("Filename or tag")} onPick={choose} />
            </Show>
          </column>
        </row>
      </Show>
      <MediaFeedback id="image" status={state().status} receipt={state().receipt} />
    </column>
  );
});

registerMessages("zh-CN", {
  "Image library": "图片库",
  "Take photo": "拍照",
  "Images": "图片",
  "Hidden": "隐藏",
  "Favorites": "收藏",
  "{view} · {count}": "{view} · {count}",
  "All images": "所有图片",
  "Back to library": "返回图片库",
  "Hidden images": "隐藏的图片",
  "No images in this view.": "此视图中没有图片。",
  "No favorites yet.": "还没有收藏。",
  "No hidden images.": "没有隐藏的图片。",
  "Export PNG": "导出 PNG",
  "Load preview": "加载预览",
  "Previous image": "上一张图片",
  "Next image": "下一张图片",
  "Adjustments": "调整",
  "Brightness · {value}": "亮度 · {value}",
  "Darker": "更暗",
  "Brighter": "更亮",
  "Rotate": "旋转",
  "Mirror": "镜像",
  "Undo mirror": "撤销镜像",
  "Color": "彩色",
  "Mono": "单色",
  "Square": "方形",
  "Full image": "完整图片",
  "Favorite": "收藏",
  "Unfavorite": "取消收藏",
  "Hide": "隐藏",
  "Unhide": "取消隐藏",
  "Tag as picked": "标记为 picked",
  "Remove picked tag": "移除 picked 标签",
  "Edit tags": "编辑标签",
  "New image tag": "新图片标签",
  "New tag": "新标签",
  "Add tag": "添加标签",
  "Cancel": "取消",
  "Remove · {name}": "移除 · {name}",
  "Remove a tag before adding another.": "请先移除一个标签再添加其他标签。",
  "This tag is already on the image.": "图片上已有此标签。",
  "Use text without control characters.": "请使用不含控制字符的文本。",
  "Use at most 32 UTF-8 bytes.": "最多使用 32 个 UTF-8 字节。",
  "Remove image": "移除图片",
  "Remove edits and library copy of {name}? The original in Home stays.": "移除 {name} 的编辑和图片库副本？Home 中的原件会保留。",
  "Filename or tag": "文件名或标签",
});
