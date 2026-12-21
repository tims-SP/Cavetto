// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/product/features/FTR-ECO-003-article-save.md
import { createMemo, createSignal, For, Show } from "solid-js";
import { Input } from "../../packages/ui-kit/solid/index.js";
import { Action, searchKey, theme } from "./app.tsx";

interface ListProps<T> {
  id: string;
  items: readonly T[];
  selected: T | undefined;
  title: (item: T) => string;
  keywords?: (item: T) => readonly string[];
  placeholder: string;
  fullTitles?: boolean;
  onPick: (item: T, index: number) => void;
}

const PAGE_SIZE = 4;

export function FilterSummary(props: { id: string; count: number; onClear: () => void }) {
  return (
    <row justify="between" align="center" flexWrap={true} gap={6}>
      <label id={props.id + "-matches"} role="status" value={String(props.count)} color={theme().muted} fontSize={13}>
        {props.count ? "Matches · " + props.count : "No matches"}
      </label>
      <Action id={props.id + "-clear"} quiet compact onClick={props.onClear}>Clear</Action>
    </row>
  );
}

// A filter narrows the list only. Typing or changing the result page must
// never open, remove, pause or replace the item in the adjacent workspace.
export function WorkList<T>(props: ListProps<T>) {
  const [query, setQuery] = createSignal("");
  const [page, setPage] = createSignal<{ offset: number; selected: number }>();
  const matches = createMemo(() => {
    const target = searchKey(query().trim());
    const indices: number[] = [];
    props.items.forEach((item, index) => {
      if (!target || searchKey(props.title(item)).includes(target)) {
        indices.push(index);
        return;
      }
      const keywords = props.keywords?.(item) ?? [];
      if (keywords.some((keyword) => searchKey(keyword).includes(target))) indices.push(index);
    });
    return indices;
  });
  const selected = () => props.selected === undefined ? -1 : props.items.indexOf(props.selected);
  const last = () => Math.max(0, Math.ceil(matches().length / PAGE_SIZE) - 1);
  const offset = createMemo(() => {
    const manual = page();
    if (manual && manual.selected === selected()) return Math.min(last(), manual.offset);
    return Math.max(0, Math.floor(matches().indexOf(selected()) / PAGE_SIZE));
  });
  const rows = createMemo(() => matches().slice(offset() * PAGE_SIZE, (offset() + 1) * PAGE_SIZE));
  function search(value: string) {
    setPage(undefined);
    setQuery(value);
  }
  function turn(delta: number) {
    setPage({ offset: Math.max(0, Math.min(last(), offset() + delta)), selected: selected() });
  }
  function label(index: number) {
    const item = props.items[index];
    if (item === undefined) return "";
    const title = props.title(item);
    if (props.fullTitles) return title;
    const letters = Array.from(title);
    return letters.length > 38 ? letters.slice(0, 37).join("") + "…" : title;
  }
  function choose(index: number) {
    const item = props.items[index];
    if (item === undefined || !rows().includes(index)) return;
    setPage(undefined);
    props.onPick(item, index);
  }
  return (
    <column id={props.id + "-list"} minWidth={0} width="full" gap={7}>
      <Input id={props.id + "-search"} name={props.placeholder} theme={theme().name}
        placeholder={props.placeholder} value={query()} onInput={search} />
      <Show when={query()}>
        <FilterSummary id={props.id} count={matches().length} onClear={() => search("")} />
      </Show>
      <For each={rows()}>
        {(index: number) => (
          <Show when={index === selected()} fallback={
            <Action id={props.id + "-pick-" + index} fullWidth quiet onClick={() => choose(index)}>
              {label(index)}
            </Action>
          }>
            <row align="center" minWidth={0} width="full" background={theme().surface} radius={9} gap={8} padding={9}>
              <panel width={3} height={20} radius={2} flexShrink={0} background={theme().ink} />
              <label id={props.id + "-selected"} flex={1} flexShrink={1} minWidth={0} fontSize={14}
                fontWeight="semibold" color={theme().ink}>{label(index)}</label>
            </row>
          </Show>
        )}
      </For>
      <Show when={last() > 0}>
        <row justify="between" gap={6} align="center" flexWrap={true}>
          <Action id={props.id + "-earlier"} compact disabled={offset() === 0} onClick={() => turn(-1)}>Earlier</Action>
          <label fontSize={13} color={theme().muted}>{offset() + 1 + " / " + (last() + 1)}</label>
          <Action id={props.id + "-later"} compact disabled={offset() >= last()} onClick={() => turn(1)}>Later</Action>
        </row>
      </Show>
    </column>
  );
}

interface SizeProps {
  id: string;
  size: number;
  onChange: (size: number) => void;
}

export function ReadingSize(props: SizeProps) {
  return (
    <row gap={8} align="center" flexWrap={true}>
      <Action id={props.id + "-smaller"} compact quiet disabled={props.size <= 14}
        onClick={() => props.onChange(Math.max(14, props.size - 2))}>Smaller</Action>
      <label id={props.id + "-size"} color={theme().muted} fontSize={13}>{props.size + " px"}</label>
      <Action id={props.id + "-larger"} compact quiet disabled={props.size >= 28}
        onClick={() => props.onChange(Math.min(28, props.size + 2))}>Larger</Action>
    </row>
  );
}
