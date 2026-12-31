// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, Show } from "solid-js";
import { Action, theme } from "./app.tsx";
import { WorkList } from "./work-list.tsx";
import { receiptText, type createImportCursor, type createRemoval } from "./media-selection.ts";
import { registerMessages, t } from "./i18n.ts";

type Library = "book" | "image" | "video";

interface ImportProps {
  id: Library;
  candidates: ReturnType<typeof createImportCursor>;
  available: boolean;
  onImport: () => void;
}

export function MediaImport(props: ImportProps) {
  const [browse, setBrowse] = createSignal<"all" | "exports">();
  // Only offer paths returned by this provider's own Home scan.
  const exports = createMemo(() => props.candidates.items().filter(path => {
    if (props.id === "image") return /^Documents\/images\/image-[0-9a-f]{16}\.png$/.test(path);
    if (props.id === "book") {
      return /^(?:Documents|Archive)\/article-[0-9a-f]{16}\.txt$/.test(path)
        || /^Documents\/books\/excerpt-[0-9a-f]{12}\.md$/.test(path);
    }
    return false;
  }));
  const choices = () => browse() === "exports" ? exports() : props.candidates.items();
  const latest = () => props.candidates.recent() === props.candidates.item();
  const title = () => props.id === "video" ? t("Add video")
    : props.id === "book" ? t("Import book") : t("Import image");
  const hint = () => props.available
    ? (props.id === "video" ? t("All available videos added.")
      : props.id === "book" ? t("All available books imported.") : t("All available images imported."))
    : (props.id === "video" ? t("Open Files to add videos to your library.")
      : props.id === "book" ? t("Open Files to add books to your library.")
        : t("Open Files to add images to your library."));
  const findPlaceholder = () => props.id === "book" ? t("Find book files in Home")
    : props.id === "image" ? t("Find image files in Home") : t("Find video files in Home");
  function choose(path: string) {
    if (!choices().includes(path)) return;
    props.candidates.pin(path);
    setBrowse(undefined);
  }
  return (
    <column minWidth={0} gap={8}>
      <row align="center" minWidth={0} flexWrap={true} gap={8}>
        <column width={204} flexGrow={1} flexShrink={1} minWidth={160} gap={3}>
          <Show when={props.candidates.item()}>
            <label id={props.id + "-origin"} fontSize={12} color={theme().muted}>
              {latest() ? t("Latest from Files") : t("From Home")}
            </label>
          </Show>
          <label id={props.id + "-candidate"} fontSize={14} color={theme().ink}>
            {props.candidates.item() ?? hint()}
          </label>
        </column>
        <Show when={!browse() && props.candidates.recent() && !latest()}>
          <Action id={props.id + "-latest"} compact quiet onClick={() => props.candidates.follow()}>Use latest</Action>
        </Show>
        <Show when={!browse() && exports().length}>
          <Action id={props.id + "-exports"} compact quiet onClick={() => setBrowse("exports")}>
            {props.id === "book" ? t("Saved articles & excerpts") : t("Exported images")}
          </Action>
        </Show>
        <Show when={browse() || props.candidates.count() > 1}>
          <Action id={props.id + "-browse"} compact quiet onClick={() => setBrowse(browse() ? undefined : "all")}>
            {browse() ? t("Cancel") : t("Browse files")}
          </Action>
        </Show>
        <Show when={!browse() && props.candidates.count() > 1}>
          <Action id={props.id + "-file-prev"} compact quiet onClick={() => props.candidates.move(-1)}>Previous file</Action>
          <Action id={props.id + "-file-next"} compact quiet onClick={() => props.candidates.move(1)}>Next file</Action>
        </Show>
        <Show when={!browse() && props.candidates.item()}>
          <Action id={props.id + "-import"} primary onClick={props.onImport}>{title()}</Action>
        </Show>
      </row>
      <Show when={browse()}>
        <Show when={browse() === "exports"}>
          <label id={props.id + "-exports-heading"} color={theme().muted} fontSize={13}>
            {exports().length ? t("Choose a saved copy to import.") : t("No more saved copies to import.")}
          </label>
        </Show>
        <WorkList id={props.id + "-source"} items={choices()}
          selected={undefined} fullTitles title={path => path} placeholder={findPlaceholder()}
          onPick={choose} />
      </Show>
    </column>
  );
}

interface RemovalProps {
  id: Library;
  removal: ReturnType<typeof createRemoval>;
  label: string;
  warning: string;
}

export function RemoveItem(props: RemovalProps) {
  return (
    <Show when={props.removal.pending()} fallback={
      <row>
        <Action id={props.id + "-remove"} danger onClick={props.removal.ask}>{props.label}</Action>
      </row>
    }>
      <column gap={8} padding={10} radius={9} background={theme().surface} minWidth={0}>
        <label id={props.id + "-warning"} color={theme().ink} fontSize={14}>{props.warning}</label>
        <row flexWrap={true} gap={8}>
          <Action id={props.id + "-remove-cancel"} onClick={props.removal.cancel}>Cancel</Action>
          <Action id={props.id + "-remove-confirm"} danger onClick={props.removal.confirm}>Confirm removal</Action>
        </row>
      </column>
    </Show>
  );
}

interface FeedbackProps {
  id: Library;
  status: string | undefined;
  receipt: Record<string, unknown> | null | undefined;
}

export function MediaFeedback(props: FeedbackProps) {
  return (
    <row align="center" minWidth={0} flexWrap={true} gap={8}>
      <label id={props.id + "-status"} color={theme().muted} fontSize={13}>{props.status || t("Ready")}</label>
      <Show when={props.receipt}>
        <label id={props.id + "-receipt"} value={JSON.stringify(props.receipt)}
          color={theme().ink} fontSize={13}>{receiptText(props.receipt)}</label>
      </Show>
    </row>
  );
}

registerMessages("zh-CN", {
  "Add video": "添加视频",
  "Import book": "导入图书",
  "Import image": "导入图片",
  "All available books imported.": "所有可用图书均已导入。",
  "All available images imported.": "所有可用图片均已导入。",
  "All available videos added.": "所有可用视频均已添加。",
  "Open Files to add books to your library.": "打开文件以将图书添加到你的资料库。",
  "Open Files to add images to your library.": "打开文件以将图片添加到你的资料库。",
  "Open Files to add videos to your library.": "打开文件以将视频添加到你的资料库。",
  "Latest from Files": "文件中的最新项",
  "From Home": "来自 Home",
  "Use latest": "使用最新项",
  "Saved articles & excerpts": "已保存的文章和摘录",
  "Exported images": "已导出的图片",
  "Cancel": "取消",
  "Browse files": "浏览文件",
  "Previous file": "上一个文件",
  "Next file": "下一个文件",
  "Choose a saved copy to import.": "选择要导入的已保存副本。",
  "No more saved copies to import.": "没有更多可导入的已保存副本。",
  "Find book files in Home": "在 Home 中查找图书文件",
  "Find image files in Home": "在 Home 中查找图片文件",
  "Find video files in Home": "在 Home 中查找视频文件",
  "Confirm removal": "确认移除",
  "Ready": "就绪",
});
