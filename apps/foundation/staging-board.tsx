// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
import { start, Heading, Action, theme } from "./app.tsx";
import { registerMessages, t } from "./i18n.ts";
import { WorkList } from "./work-list.tsx";
import { Show, createMemo, createSignal } from "solid-js";

interface BoardItem {
  id: string;
  title: string;
  canRead?: boolean;
}

interface BoardState {
  items: BoardItem[];
  saveBlocked?: boolean;
  unavailable?: boolean;
  storageDenied?: boolean;
}

start<BoardState>({ items: [] }, (state, request) => {
  const [titles, setTitles] = createSignal(false);
  const [selection, setSelection] = createSignal<{ first?: string; id: string } | undefined>(previous => {
    const { items, unavailable } = state();
    if (unavailable) return previous;
    const first = items[0]?.id;
    if (!first) return;
    if (previous && (previous.first === first || previous.first === undefined)
      && items.some(entry => entry.id === previous.id)) {
      return previous.first === first ? previous : { first, id: previous.id };
    }
    return { first, id: first };
  });
  function retryBoard() {
    if (!state().unavailable || state().storageDenied) return;
    // A restored collection may have a different head. Match by digest once,
    // then follow new collections to the front as usual.
    setSelection(previous => previous && { id: previous.id });
    request("retry_board");
  }
  // Remember only the reference used for Save as. Files owns the receipt
  // and a retry must start a fresh exchange with a new destination choice.
  const [lastRequest, setLastRequest] = createSignal<string | undefined>(previous =>
    state().items.some(entry => entry.id === previous) ? previous : undefined);
  const position = () => {
    const { items } = state();
    const selected = selection();
    if (!selected) return 0;
    return Math.max(0, items.findIndex(entry => entry.id === selected.id));
  };
  const item = () => state().items[position()];
  const previousRequest = createMemo(() => {
    const id = lastRequest();
    if (!id || id === item()?.id || state().unavailable || state().saveBlocked) return;
    return state().items.find(entry => entry.id === id && entry.canRead === true);
  });
  function saveAs() {
    const entry = item();
    if (!entry || state().unavailable || state().saveBlocked) return;
    setLastRequest(entry.canRead === true ? entry.id : undefined);
    request("save_as", { id: entry.id });
  }
  // A disconnected Reader can leave the same references on Board with no
  // readable titles. Unmount the search field, but keep the selected ID.
  const hasTitles = createMemo(() => state().items.some(entry => entry.canRead !== false));
  const nextReadable = createMemo(() => {
    if (item()?.canRead !== false || state().unavailable) return;
    const { items } = state();
    const start = position();
    for (let offset = 1; offset < items.length; offset++) {
      const candidate = items[(start + offset) % items.length];
      if (candidate?.canRead === true) return candidate;
    }
  });
  const choose = (entry: BoardItem) => {
    const first = state().items[0];
    if (first) setSelection({ first: first.id, id: entry.id });
  };
  const move = (delta: number) => {
    const { items } = state();
    if (items.length < 2) return;
    const next = (position() + items.length + delta) % items.length;
    const entry = items[next];
    if (entry) choose(entry);
  };
  const readCollected = (entry: BoardItem) => {
    if (entry.canRead !== true || state().unavailable === true) return;
    request("read_collected", { id: entry.id });
  };
  return (
    <column id="board" gap={12} width="full" minWidth={0} flexShrink={0}>
      <row align="center" justify="between" gap={8} flexWrap={true}>
        <Heading>Staging board</Heading>
        <Show when={!state().unavailable}>
          <label id="board-count" color={theme().muted} fontSize={14}>
            {t("Articles  ·  {count}", { count: state().items.length })}
          </label>
        </Show>
      </row>
      <Show when={!state().unavailable} fallback={
        <column gap={10} minWidth={0} background={theme().group} padding={16} radius={12}>
          <label id="board-unavailable" color={theme().bad}>
            {state().storageDenied
              ? t("{board} storage access is unavailable. Saved articles have not been removed.", { board: t("Board") })
              : t("Cannot read this collection. Check your saved data and file access, then retry.")}
          </label>
          <Show when={!state().storageDenied}>
            <row>
              <Action id="board-retry" onClick={retryBoard}>Retry</Action>
            </row>
          </Show>
        </column>
      }>
        <Show when={item()} fallback={
          <column id="board-empty" minWidth={0} padding={18} radius={12} gap={8} background={theme().group}>
            <Heading level={2}>Keep articles for later</Heading>
            <label color={theme().muted}>{t("Use Add to board in {reader}. You can save a copy to Documents or Archive here.", { reader: t("Reader") })}</label>
          </column>
        }>
          <row width="full" minWidth={0} gap={12} align="start" flexWrap={true}>
            <Show when={state().items.length > 1}>
              <column width={260} flexGrow={1} flexShrink={1} minWidth={236} radius={12}
                padding={8} gap={10} background={theme().group}>
                <row flexWrap={true} gap={6} align="center" justify="between">
                  <Action id="board-prev" compact onClick={() => move(-1)}>Previous</Action>
                  <label id="board-position" color={theme().muted} fontSize={13}>
                    {position() + 1 + " / " + state().items.length}
                  </label>
                  <Action id="board-next" compact onClick={() => move(1)}>Next</Action>
                  <Show when={hasTitles()}>
                    <Action id="board-titles" compact quiet onClick={() => setTitles(!titles())}>
                      {titles() ? t("Close") : t("Titles")}
                    </Action>
                  </Show>
                </row>
                <Show when={titles() && hasTitles()}>
                  <WorkList id="board" items={state().items} selected={item()}
                    title={(entry: BoardItem) => entry.title} placeholder={t("Search collected titles")} onPick={choose} />
                </Show>
              </column>
            </Show>
            <column width={368} flexGrow={3} flexShrink={1} minWidth={236} gap={12} padding={2}>
              <label id="board-title" width="full" color={theme().ink} fontWeight="bold" fontSize={24}>
                {item()?.title}
              </label>
              <row flexWrap={true} gap={8} align="center" justify="between">
                <Action id="board-read" disabled={item()?.canRead !== true}
                  onClick={() => { const entry = item(); if (entry) readCollected(entry); }}>{t("Open in {reader}", { reader: t("Reader") })}</Action>
                <Action id="save-as" primary disabled={state().saveBlocked === true} onClick={saveAs}>Save as…</Action>
                <Action id="board-remove" danger onClick={() => request("remove", { id: item()?.id })}>Remove from board</Action>
              </row>
              <Show when={item()?.canRead !== true}>
                <label id="read-unavailable" width="full" color={theme().muted}>
                  {item()?.canRead === false && !state().saveBlocked
                    ? t("Reopen the original feed in {reader} to read or save this article again.", { reader: t("Reader") })
                    : t("This item cannot be opened in {reader}.", { reader: t("Reader") })}
                </label>
                <Show when={nextReadable()}>
                  <row flexWrap={true}>
                    <Action id="board-next-readable" compact onClick={() => {
                      const next = nextReadable();
                      if (next) choose(next);
                    }}>Next readable article</Action>
                  </row>
                </Show>
              </Show>
              <Show when={state().saveBlocked === true}>
                <label id="save-blocked" width="full" color={theme().warn}>{t("Saving requires both connections. Review {reader} to {board} and {board} to {files} in Apps.", { reader: t("Reader"), board: t("Board"), files: t("Files") })}</label>
              </Show>
              <panel height={1} width="full" background={theme().line} />
              <Show when={previousRequest()}>
                <row flexWrap={true}>
                  <Action id="board-last-request" compact onClick={() => {
                    const entry = previousRequest();
                    if (entry) choose(entry);
                  }}>Return to last save request</Action>
                </row>
              </Show>
              <label width="full" color={theme().muted}>{t("Save a text copy to Documents or Archive. The original feed stays unchanged.")}</label>
              <label color={theme().muted} fontSize={13}>{t("Removing a reference keeps all saved copies.")}</label>
            </column>
          </row>
        </Show>
      </Show>
    </column>
  );
});

registerMessages("zh-CN", {
  "Reader": "阅读器",
  "Board": "看板",
  "Files": "文件",
  "Staging board": "暂存看板",
  "Articles  ·  {count}": "文章 · {count}",
  "{board} storage access is unavailable. Saved articles have not been removed.": "{board}存储访问不可用。已保存的文章未被移除。",
  "Cannot read this collection. Check your saved data and file access, then retry.": "无法读取此合集。请检查已保存的数据和文件访问权限，然后重试。",
  "Retry": "重试",
  "Keep articles for later": "保存文章供稍后阅读",
  "Use Add to board in {reader}. You can save a copy to Documents or Archive here.": "在{reader}中使用“添加到看板”。你可以在这里将副本保存到文档或归档。",
  "Previous": "上一个",
  "Next": "下一个",
  "Close": "关闭",
  "Titles": "标题",
  "Search collected titles": "搜索已收集的标题",
  "Open in {reader}": "在{reader}中打开",
  "Save as…": "另存为…",
  "Remove from board": "从看板中移除",
  "Reopen the original feed in {reader} to read or save this article again.": "在{reader}中重新打开原始订阅源，以再次阅读或保存此文章。",
  "This item cannot be opened in {reader}.": "此项目无法在{reader}中打开。",
  "Next readable article": "下一篇可读文章",
  "Saving requires both connections. Review {reader} to {board} and {board} to {files} in Apps.": "保存需要两条连接。请在“应用”中检查{reader}到{board}以及{board}到{files}。",
  "Return to last save request": "返回上次保存请求",
  "Save a text copy to Documents or Archive. The original feed stays unchanged.": "将文本副本保存到文档或归档。原始订阅源保持不变。",
  "Removing a reference keeps all saved copies.": "移除引用会保留所有已保存的副本。",
});
