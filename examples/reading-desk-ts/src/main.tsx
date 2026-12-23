// Spec: docs/product/features/FTR-ECO-001-reading-desk.md
import { createSignal, Show } from "solid-js";
import { mount, storage } from "@cavetto/sdk";
import { Button, Card, Input, Label } from "@cavetto/sdk/ui";
import { themes } from "@cavetto/sdk/tokens";

const articles = [
  { id: "garden-v1", title: "The winter garden", text: "Seed catalogues arrived while the garden paths were still frozen." },
  { id: "station-v1", title: "The hill station", text: "By sunset the station clock was the only light on the platform." },
] as const;

type ArticleId = typeof articles[number]["id"];
type DeskState = {
  version: 1;
  layout: "columns" | "rows" | null;
  collected: ArticleId | null;
};

const stateKey = "reading-desk";
const emptyDesk: DeskState = { version: 1, layout: null, collected: null };

function readDesk(value: unknown): DeskState | undefined {
  if (value === null) return emptyDesk;
  if (typeof value !== "object" || !value || Object.keys(value).length !== 3 ||
      !("version" in value) || value.version !== 1 ||
      !("layout" in value) || (value.layout !== null && value.layout !== "rows" && value.layout !== "columns") ||
      !("collected" in value)) return;
  const collected = articles.find(article => article.id === value.collected)?.id;
  if (value.collected !== null && collected === undefined) return;
  return { version: 1, layout: value.layout, collected: collected ?? null };
}

function ReadingDesk() {
  const saved = storage.get(stateKey);
  const initial = saved.ok ? readDesk(saved.value) : undefined;
  const [desk, setDesk] = createSignal(initial ?? emptyDesk);
  const [status, setStatus] = createSignal(
    !saved.ok ? "Private storage unavailable · " + saved.code :
    !initial ? "Saved Reading Desk state could not be read." : "",
  );
  const [articleIndex, setArticleIndex] = createSignal(0);
  const article = () => articles[articleIndex()] ?? articles[0];
  const collection = () => articles.find(item => item.id === desk().collected);
  const stacked = () => desk().layout === "rows";

  function update(next: DeskState) {
    if (!initial) return;
    const result = storage.set(stateKey, next);
    if (!result.ok) {
      setStatus("Not saved · " + result.code);
      return;
    }
    setDesk(next);
    setStatus("");
  }

  function panels() {
    return <>
      <column id="desk-reader" flex={1} gap={12}>
        <Card title="Feed reader">
          <row gap={8} flexWrap={true}>
            <Button id="cavetto.feed-4" label="Collect" disabled={!initial}
              onClick={() => update({ ...desk(), collected: article().id })} />
            <Button id="cavetto.feed-5" label="Next article" variant="outline"
              onClick={() => setArticleIndex(index => (index + 1) % articles.length)} />
          </row>
          <Label id="desk-article-title">{article().title}</Label>
          <Label id="desk-article-text">{article().text}</Label>
        </Card>
      </column>
      <column id="desk-board" flex={1} gap={12}>
        <Card title="Staging Board">
          <row gap={8}>
            <Button id="cavetto.board-4" label="Choose destination" disabled={true} />
          </row>
          <Label id="desk-collected-title">{collection()?.title ?? "No article collected"}</Label>
        </Card>
      </column>
      <column id="desk-files" flex={1} gap={12}>
        <Card title="File manager">
          <Label>External export is unavailable in this example.</Label>
          <Input id="filename" name="Filename" disabled={true} />
          <row gap={8} flexWrap={true}>
            <Button id="cavetto.files-4" label="Save" disabled={true} />
            <Button id="cavetto.files-5" label="Cancel" variant="outline" disabled={true} />
          </row>
        </Card>
      </column>
    </>;
  }

  return (
    <column id="reading-desk" width="full" height="full" overflow="scroll"
      background={themes.dark.background} color={themes.dark.foreground} padding={24} gap={16}>
      <label fontSize={24} fontWeight="semibold">Reading Desk</label>
      <row gap={8} flexWrap={true}>
        <Button id="layout" label={stacked() ? "Show columns" : "Stack panels"} disabled={!initial}
          onClick={() => update({ ...desk(), layout: stacked() ? "columns" : "rows" })} />
        <Button id="reset" label="Reset layout" variant="outline" disabled={!initial || desk().layout === null}
          onClick={() => update({ ...desk(), layout: null })} />
      </row>
      <Show when={status()}><label id="desk-status" role="status">{status()}</label></Show>
      <Show when={stacked()} fallback={<row id="desk-columns" gap={16}>{panels()}</row>}>
        <column id="desk-rows" gap={16}>{panels()}</column>
      </Show>
    </column>
  );
}

mount(ReadingDesk);
