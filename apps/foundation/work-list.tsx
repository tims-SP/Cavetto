// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/product/features/FTR-ECO-003-article-save.md
import { createEffect, createMemo, createSignal, flush, For, onCleanup, Show, untrack } from "solid-js";
import { Button, Input } from "../../packages/ui-kit/solid/index.js";
import { Action, searchKey, theme } from "./app.tsx";

interface ListProps<T> {
  id: string;
  items: readonly T[];
  selected: T | undefined;
  itemKey?: (item: T) => string;
  title: (item: T) => string;
  rowLabel?: (item: T) => string;
  keywords?: (item: T) => readonly string[];
  placeholder: string;
  fullTitles?: boolean;
  viewport?: {
    restore: () => number;
    remember: (item: T) => void;
  } | undefined;
  beforePick?: () => boolean;
  onPick: (item: T, index: number) => void;
}

const PAGE_SIZE = 4;
const ROW_HEIGHT = 54;

export function compactListTitle(title: string, prefix = "") {
  const letters = Array.from(title);
  const room = 38 - Array.from(prefix).length;
  if (letters.length <= room) return prefix + title;
  // A disambiguated path needs the filename at the end, not the repeated directory.
  return prefix ? prefix + "…" + letters.slice(1 - room).join("") : letters.slice(0, room - 1).join("") + "…";
}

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
  const filter = createMemo(() => searchKey(query().trim()));
  type Selection = { key: string | number };
  const [page, setPage] = createSignal<{ offset: number; owner: Selection }>();
  const matches = createMemo(() => {
    const target = filter();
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
  // A keyed selection can move when the host refreshes the list. A different
  // selection retires the manual page even if the original key later returns.
  const selection = createMemo<Selection>(previous => {
    const index = selected();
    const item = props.items[index];
    const key = item === undefined || !props.itemKey ? index : props.itemKey(item);
    return previous?.key === key ? previous : { key };
  });
  const last = () => Math.max(0, Math.ceil(matches().length / PAGE_SIZE) - 1);
  const offset = createMemo(() => {
    const manual = page();
    if (manual && manual.owner === selection()) return Math.min(last(), manual.offset);
    return Math.max(0, Math.floor(matches().indexOf(selected()) / PAGE_SIZE));
  });
  const scrolling = createMemo(() => !!props.viewport && !query().trim() && last() > 0);
  const rows = createMemo(() => scrolling() ? matches()
    : matches().slice(offset() * PAGE_SIZE, (offset() + 1) * PAGE_SIZE));
  // The same source row can move to a different button position after a
  // search. Retire its listeners with the page, preserving ordinary ticks.
  const resultPage = createMemo(() => scrolling() ? undefined : { filter: filter(), offset: offset() });
  function search(value: string) {
    setPage(undefined);
    setQuery(value);
  }
  function turn(owner: NonNullable<ReturnType<typeof resultPage>>, delta: -1 | 1) {
    flush();
    if (resultPage() !== owner) return;
    const next = owner.offset + delta;
    if (next >= 0 && next <= last()) setPage({ offset: next, owner: selection() });
  }
  function label(index: number) {
    const item = props.items[index];
    if (item === undefined) return "";
    if (props.rowLabel) return props.rowLabel(item);
    const title = props.title(item);
    return props.fullTitles ? title : compactListTitle(title);
  }
  // The public row ID follows its index. Retire the listener if that slot changes owners.
  function pickKey(index: number) {
    if (index === selected()) return;
    if (!props.itemKey) return "pick";
    const item = props.items[index];
    return item === undefined ? undefined : `pick-${props.itemKey(item)}`;
  }
  function bindPick(index: number, key: string) {
    let mounted = true;
    onCleanup(() => { mounted = false; });
    return createMemo(() => {
      const owner = selection();
      return () => {
        // A queued selection change can leave this same row mounted.
        flush();
        if (!mounted || selection() !== owner || props.beforePick?.() === false) return;
        const item = props.items[index];
        if (!mounted || selection() !== owner || item === undefined
          || !rows().includes(index) || pickKey(index) !== key) return;
        setPage(undefined);
        props.onPick(item, index);
      };
    });
  }
  function Rows() {
    return (
      <For each={rows()}>
        {(index: number) => (
          <Show when={pickKey(index)} keyed fallback={
            <row align="center" minWidth={0} width="full" background={theme().surface} radius={9} gap={8} padding={9}>
              <panel width={3} height={20} radius={2} flexShrink={0} background={theme().ink} />
              <label id={props.id + "-selected"} flex={1} flexShrink={1} minWidth={0} fontSize={14}
                fontWeight="semibold" color={theme().ink}>{label(index)}</label>
            </row>
          }>
            {key => {
              const choose = bindPick(index, key);
              return <Action id={props.id + "-pick-" + index} fullWidth quiet onClick={choose()}>
                {label(index)}
              </Action>;
            }}
          </Show>
        )}
      </For>
    );
  }
  function WindowedRows() {
    // Only the full, unfiltered list owns an anchor. A reveal targets a row
    // once on mount, never a saved pixel offset or an article selection.
    const target = untrack(() => props.viewport?.restore() ?? -1);
    const [requested, setJump] = createSignal<number | undefined>(
      target >= 0 ? target : untrack(() => Math.max(0, selected())));
    // The list may shrink before the requested range arrives. Use the same
    // reachable target for the reveal and its acknowledgement.
    const jump = () => {
      const index = requested();
      return index === undefined || !rows().length ? undefined : Math.min(index, rows().length - 1);
    };
    // Do not mutate the Scene on each wheel observation. The shell can
    // then process an entire burst against the same mounted controls.
    let visible = { start: 0, end: PAGE_SIZE };
    let measured = false;
    let previous = untrack(selected);
    createEffect(selected, index => {
      // A newer selection supersedes a pending page jump even inside the old viewport.
      if (index !== previous && index >= 0 &&
          (untrack(requested) !== undefined || index < visible.start || index >= visible.end)) {
        setJump(index);
      }
      previous = index;
    });
    function step(direction: -1 | 1) {
      const { start, end } = visible;
      const partial = end - start > PAGE_SIZE;
      if (direction < 0) {
        if (start || partial) setJump(Math.max(0, start - PAGE_SIZE));
      } else if (end < rows().length || partial) {
        setJump(Math.min(rows().length - 1, end + PAGE_SIZE - 1));
      }
    }
    function observe(event: { value?: { visibleStart: number; visibleEnd: number } }) {
      if (!event.value || !scrolling()) return;
      const { visibleStart: start, visibleEnd: end } = event.value;
      if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end)
        || start < 0 || end <= start || end > props.items.length) return;
      const pending = jump();
      if (pending !== undefined && (pending < start || pending >= end)) return;
      setJump(undefined);
      visible = { start, end };
      if (measured) {
        const item = props.items[end <= PAGE_SIZE ? 0 : end - 1];
        if (item !== undefined) props.viewport?.remember(item);
      }
      measured = true;
    }
    return (
      <>
        <virtual_list id={props.id + "-viewport"} width="full" height={PAGE_SIZE * ROW_HEIGHT}
          itemCount={rows().length} itemHeight={ROW_HEIGHT} scrollToIndex={jump()} onRangeChange={observe}>
          <Rows />
        </virtual_list>
        <row justify="between" gap={6} align="center" flexWrap={true}>
          <Action id={props.id + "-earlier"} compact onClick={() => step(-1)}>Earlier</Action>
          <label fontSize={13} color={theme().muted}>{rows().length + " titles"}</label>
          <Action id={props.id + "-later"} compact onClick={() => step(1)}>Later</Action>
        </row>
      </>
    );
  }
  return (
    <column id={props.id + "-list"} minWidth={0} width="full" gap={7}>
      <Input id={props.id + "-search"} name={props.placeholder} theme={theme().name}
        placeholder={props.placeholder} value={query()} onInput={search} />
      <Show when={query()}>
        <FilterSummary id={props.id} count={matches().length} onClear={() => search("")} />
      </Show>
      <Show when={resultPage()} keyed fallback={<WindowedRows />}>
        {current => <>
          <Rows />
          <Show when={last() > 0}>
            <row justify="between" gap={6} align="center" flexWrap={true}>
              <Action id={props.id + "-earlier"} compact disabled={offset() === 0} onClick={() => turn(current, -1)}>Earlier</Action>
              <label fontSize={13} color={theme().muted}>{offset() + 1 + " / " + (last() + 1)}</label>
              <Action id={props.id + "-later"} compact disabled={offset() >= last()} onClick={() => turn(current, 1)}>Later</Action>
            </row>
          </Show>
        </>}
      </Show>
    </column>
  );
}

// Mount under the current reading position's key. The displayed number starts at one.
export function ReadingJump(props: {
  id: string;
  unit: "Page" | "Passage";
  count: number;
  position: number;
  disabled?: boolean;
  onJump: (position: number) => void;
  children?: unknown;
}) {
  const [open, setOpen] = createSignal(false);
  function Panel() {
    let mounted = true;
    onCleanup(() => { mounted = false; });
    const [draft, setDraft] = createSignal("");
    const target = createMemo(() => {
      const text = draft().trim();
      const number = /^[0-9]+$/.test(text) ? Number(text) : 0;
      if (Number.isSafeInteger(number) && number >= 1 && number <= props.count) return number - 1;
    });
    const invalid = () => !!draft() && target() === undefined;
    function submit(text: string) {
      flush();
      const position = target();
      if (!mounted || props.disabled || text !== draft() || position === undefined || position === props.position) return;
      props.onJump(position);
    }
    const go = createMemo(() => {
      const text = draft();
      return () => submit(text);
    });
    return (
      <column gap={6} minWidth={0} width="full">
        <Input id={props.id + "-number"} name={props.unit + " number"} theme={theme().name}
          placeholder={props.unit + " 1–" + props.count} disabled={props.disabled} invalid={invalid()}
          value={draft()} onInput={setDraft} onChange={submit} />
        <row gap={6} align="center" flexWrap={true}>
          <Action id={props.id + "-go"} compact onClick={go()}
            disabled={props.disabled || target() === undefined || target() === props.position}>Go</Action>
          <Show when={invalid() || target() === props.position}>
            <label role="status" fontSize={13} color={theme().muted}>
              {invalid() ? "Enter a number from 1 to " + props.count : "Already here"}
            </label>
          </Show>
        </row>
        {props.children}
      </column>
    );
  }
  return (
    <>
      <Button id={props.id} theme={theme().name} size="sm" variant="outline" expanded={open()}
        name={props.unit === "Page" ? "Go to page" : "Go to passage or bookmark"}
        label="Go to…" disabled={props.disabled} onClick={() => setOpen(value => !value)} />
      <Show when={open()}><Panel /></Show>
    </>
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
