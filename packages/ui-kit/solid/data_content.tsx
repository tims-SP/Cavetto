import { createMemo, createSignal, For, Show, type Element } from "solid-js";
import { themes } from "../tokens.js";
import { Button } from "./base.jsx";
import { Slider } from "./inputs.jsx";
import { controlName, liveChoice, type ControlProps } from "./control";

interface BaseProps { id?: string | undefined; children?: unknown; }
interface ScrollAreaProps extends BaseProps { height?: number | string | undefined; width?: number | string | undefined; }
interface SidebarProps extends BaseProps { collapsed?: boolean | undefined; width?: number | undefined; }
interface ResizableProps extends BaseProps, ControlProps {
  /** Legacy left:right flex weight; use percent for controlled layouts. */
  split?: number | undefined;
  percent?: number | undefined;
  defaultPercent?: number | undefined;
  minPercent?: number | undefined;
  maxPercent?: number | undefined;
  onPercentChange?: ((value: number) => void) | undefined;
  left?: unknown;
  right?: unknown;
}
interface TableColumn { header: string; key: string; sortable?: boolean; render?: (row: () => TableRow) => Element; }
type TableRow = Record<string, unknown>;
interface TableProps extends BaseProps {
  name?: string | undefined;
  columns?: TableColumn[] | undefined;
  rows?: TableRow[] | undefined;
}
interface DataTableProps extends TableProps {
  onSort?: ((key: string) => void) | undefined;
  rowKey?: ((row: TableRow, index: number) => string | number) | undefined;
  selectedRowId?: string | number | undefined;
  onRowSelect?: ((id: string | number, row: TableRow) => void) | undefined;
  theme?: "dark" | "light" | undefined;
  height?: number | undefined;
  rowHeight?: number | undefined;
}
interface ChartProps extends BaseProps {
  name?: string | undefined;
  values?: readonly number[] | undefined;
  width?: number | string | undefined;
  height?: number | string | undefined;
  onClick?: ((event: unknown) => void) | undefined;
}
interface BubbleProps extends BaseProps { text?: unknown; }
interface CodeToken {
  readonly text: string;
  readonly color?: string | undefined;
}
interface CodeBlockProps extends BaseProps {
  code?: unknown;
  /** Caller-highlighted tokens. Each line must reproduce the corresponding source line. */
  highlightedLines?: readonly (readonly CodeToken[])[] | undefined;
  /** Explicit user copy action. The caller provides its authorized write operation. */
  onCopy?: ((text: string) => { readonly ok: boolean }) | undefined;
}
interface TraceSpan {
  id?: string | undefined;
  name: string;
  status: string;
  description?: string | undefined;
  /** Presentation content supplied by the caller, shown only while expanded. */
  details?: Element;
}
interface TraceProps extends BaseProps { spans?: readonly TraceSpan[] | undefined; }
interface MessageProps extends BaseProps { author?: unknown; text?: unknown; }
interface AttachmentProps extends BaseProps {
  label?: unknown;
  fileName?: unknown;
  theme?: "dark" | "light" | undefined;
  onPick?: (() => unknown) | undefined;
}

/** UI Kit primitive for the `ScrollArea` component. */
export function ScrollArea(props: ScrollAreaProps) {
  return (
    <scroll id={props.id} height={props.height || 240} width={props.width}>
      {props.children}
    </scroll>
  );
}

/** UI Kit primitive for the `Sidebar` component. */
export function Sidebar(props: SidebarProps) {
  return (
    <column id={props.id} width={props.collapsed ? 56 : props.width || 220} background={themes.dark.card} color={themes.dark.cardForeground} padding={8} gap={6}>
      {props.children}
    </column>
  );
}

/** UI Kit primitive for the `Resizable` component. */
export function Resizable(props: ResizableProps) {
  const [local, setLocal] = createSignal(props.defaultPercent ?? 50);
  const id = () => props.id || "resizable";
  const range = createMemo(() => {
    const min = props.minPercent ?? 20, max = props.maxPercent ?? 80;
    const raw = props.percent ?? (props.split === undefined ? local() : props.split / (1 + props.split) * 100);
    const valid = [min,max,raw].every(Number.isFinite) && min >= 0 && max <= 100 && min < max
      && (props.split === undefined || (Number.isFinite(props.split) && props.split >= 0));
    return {min,max,valid,value:valid ? Math.min(max,Math.max(min,raw)) : 50};
  });
  const disabled = () => !!props.disabled ||
    ((props.percent !== undefined || props.split !== undefined) && !props.onPercentChange);
  function commit(value: number) {
    const current=range();
    if (!current.valid || disabled() || !Number.isFinite(value) || value < current.min || value > current.max || value === current.value) return;
    if (props.percent === undefined && props.split === undefined) setLocal(value);
    props.onPercentChange?.(value);
  }
  return <column id={props.id} minWidth={0} width="full" gap={8}>
    <Show when={range().valid} fallback={
      <label id={id()+"-invalid"} role="alert" invalid={true}>Invalid panel split bounds</label>
    }>
      <column minWidth={0} width="full" gap={8}>
        <row id={id()+"-panels"} minWidth={0} width="full" gap={4}>
          <panel id={id()+"-left"} width={0} minWidth={0} flex={range().value/100}>{props.left}</panel>
          <divider width={1} />
          <panel id={id()+"-right"} width={0} minWidth={0} flex={1-range().value/100}>{props.right}</panel>
        </row>
        <Slider id={id()+"-control"} name={props.name ?? "Panel split"} theme={props.theme}
          min={range().min} max={range().max} step={5} value={range().value} disabled={disabled()}
          description={props.description ?? "Adjust the available width between the two panels. Changes commit when the drag is released."}
          onValueChange={commit}/>
        <label id={id()+"-sizes"}>{"Left "+range().value+"% · Right "+(100-range().value)+"%"}</label>
      </column>
    </Show>
  </column>;
}

/** UI Kit primitive for the `Table` component. */
export function Table(props: TableProps) {
  const cols = () => props.columns || [];
  const rows = () => props.rows || [];
  return (
    <column id={props.id} role="table" name={controlName(props.name)} borderColor={themes.dark.border} borderWidth={1} radius={6}>
      <row role="row" background={themes.dark.secondary} color={themes.dark.secondaryForeground} padding={6} gap={8}>
        <For each={cols()}>
          {(c: TableColumn) => <label role="columnheader" fontWeight="bold" flex={1}>{c.header}</label>}
        </For>
      </row>
      <For each={rows()}>
        {(r: TableRow) => (
          <row role="row" padding={6} gap={8}>
            <For each={cols()}>
              {(c: TableColumn) => <label role="cell" flex={1}>{String(r[c.key] ?? "")}</label>}
            </For>
          </row>
        )}
      </For>
    </column>
  );
}

// UTF-16 slices can end in an unpaired surrogate. Keep normal URI keys
// unchanged and distinct from the literal percent sign in a "%u" escape.
function tableKey(key: string) {
  const unpaired = /[\uD800-\uDFFF]/u;
  if (!unpaired.test(key)) return encodeURIComponent(key);
  return Array.from(key, ch => unpaired.test(ch)
    ? "%u" + ch.charCodeAt(0).toString(16).toUpperCase()
    : encodeURIComponent(ch)).join("");
}

/** UI Kit primitive for the `DataTable` component. */
export function DataTable(props: DataTableProps) {
  const id = () => props.id || "data-table";
  const palette = () => themes[props.theme ?? "dark"];
  const rowHeight = createMemo(() => {
    const height = props.rowHeight ?? 28;
    const step = Math.fround(height);
    return Number.isFinite(step) && step >= 1 ? height : 28;
  });
  const selected = (key: string) => props.selectedRowId !== undefined && String(props.selectedRowId) === key;
  const RenderCell = (cell: { render: (row: () => TableRow) => Element; row: () => TableRow }) => cell.render(cell.row);
  // Iterate stable keys, not newly allocated row objects. Applications own
  // sorting, filtering and pagination; replacing rows must update live cells.
  const records = createMemo(() => {
    const entries = new Map<string, {key: string | number; row: TableRow}>();
    (props.rows ?? []).forEach((row, index) => {
      const key = props.rowKey?.(row, index) ?? row.id ?? index;
      if ((typeof key !== "string" && typeof key !== "number") ||
          (typeof key === "number" && !Number.isFinite(key)) || String(key).length === 0 || entries.has(String(key))) {
        throw new Error("DataTable rows require unique string or finite numeric keys");
      }
      entries.set(String(key), {key, row});
    });
    return entries;
  });
  const keys = createMemo(() => Array.from(records().keys()));
  const columns = () => props.columns ?? [];
  // A selectable row is one button. Only structured rows expose individual
  // cells. Count the header first and index the whole page before windowing.
  const exposeCells = createMemo(() => !props.onRowSelect && columns().length > 0);
  return (
    <column id={props.id} role="grid" name={controlName(props.name)} gap={4}
      aria-rowcount={exposeCells() ? keys().length + 1 : undefined}
      aria-colcount={exposeCells() ? columns().length : undefined}>
      <row role={exposeCells() ? "row" : undefined} aria-rowindex={exposeCells() ? 1 : undefined}
        background={palette().secondary} color={palette().secondaryForeground} padding={[6, 4, 6, 4]} gap={8}>
        <For each={columns()}>
          {(column, index) => <panel flex={1} role={exposeCells() ? "columnheader" : undefined}
            aria-colindex={exposeCells() ? index() + 1 : undefined}>
            <Show when={column.sortable === false ? undefined : props.onSort} keyed
              fallback={<label flex={1} fontWeight="bold">{column.header}</label>}>
              {sort => {
                const current = liveChoice(() => column);
                return <button id={id() + "-sort-" + tableKey(column.key)} variant="ghost" size="sm"
                  onClick={(event: unknown) => { if (current(event)) sort(column.key); }}>{column.header}</button>;
              }}
            </Show>
          </panel>}
        </For>
      </row>
      <virtual_list id={id() + "-vlist"} role={exposeCells() ? "rowgroup" : undefined}
        itemCount={keys().length} itemHeight={rowHeight()}
        height={props.height ?? Math.min(224, Math.max(rowHeight(), keys().length * rowHeight()))}>
        <For each={keys()}>
          {(key, rowIndex) => {
            const item = () => records().get(key)!;
            const Cells = () => <For each={columns()}>
              {(column, index) => <panel flex={1} role={exposeCells() ? "gridcell" : undefined}
                aria-colindex={exposeCells() ? index() + 1 : undefined}>
                <Show when={column.render} keyed
                  fallback={<label flex={1}>{String(item().row[column.key] ?? "")}</label>}>
                  {render => <RenderCell render={render} row={() => item().row}/>}
                </Show>
              </panel>}
            </For>;
            return <panel height={rowHeight()}><Show when={props.onRowSelect} keyed fallback={
              <row id={id() + "-row-" + tableKey(key)} padding={4} gap={8}
                role={exposeCells() ? "row" : undefined} aria-rowindex={exposeCells() ? rowIndex() + 2 : undefined}>
                <Cells/>
              </row>
            }>
              {select => {
                const current = liveChoice(item);
                return <button id={id() + "-row-" + tableKey(key)} padding={4} gap={8}
                  height={rowHeight()} selected={selected(key)}
                  background={selected(key) ? palette().secondary : palette().background}
                  color={palette().foreground} onClick={(event: unknown) => {
                    const record = current(event);
                    if (record) select(record.key, record.row);
                  }}>
                  <Cells/>
                </button>;
              }}
            </Show></panel>;
          }}
        </For>
      </virtual_list>
    </column>
  );
}

export { Calendar, DatePicker } from "./calendar";
export { Carousel, Pagination } from "./navigation";

/** UI Kit primitive for the `Chart` component. */
export function Chart(props: ChartProps): Element {
  // A previous click in this host batch may have rebound the canvas.
  const current = liveChoice(() => props.onClick);
  const click = (event: unknown) => current(event)?.(event);
  const values = () => props.values ?? [];
  const points = createMemo(() => values().flatMap((value, index) =>
    Number.isFinite(value) && value > 0 ? [{ index, value }] : []));
  const indices = createMemo(() => points().map(point => point.index));
  const [selected, select] = createSignal<number | undefined>(previous => {
    const available = indices();
    return previous !== undefined && available.includes(previous) ? previous : undefined;
  });
  const pointName = (index: number) => `Point ${index + 1}: ${values()[index]}`;
  const selectedName = () => {
    const index = selected();
    return index === undefined ? undefined : pointName(index);
  };

  const commands = createMemo(() => {
    const data = points();
    const max = data.reduce((high, point) => Math.max(high, point.value), 122);
    return data.map(({ index, value }) => {
      // The renderer uses f32 and omits zero-height rectangles. Keep each
      // selectable positive value visible even at extreme scale ratios.
      const height = Math.max(1, value * (122 / max));
      return {
        kind: "rect", x: 12 + index * 38, y: 130 - height, w: 26, h: height,
        color: { r: 0.51, g: 0.616, b: 0.537, a: 1.0 },
        radius: Math.min(4, height / 2),
      };
    });
  });

  return (
    <column gap={4}>
      <custom_paint id={props.id} name={props.name} width={props.width} height={props.height}
        onClick={props.onClick ? click : undefined} paintCommands={commands()} />
      <Show when={indices().length > 0}>
        {/* The host's radio group keeps one Tab stop and routes arrow keys to the choices. */}
        <row id={props.id ? `${props.id}-points` : undefined} role="radiogroup"
          name={props.name || "Chart data points"} gap={4} flexWrap={true}>
          <For each={indices()}>
            {(index: number) => {
              const active = () => selected() === index;
              return (
                <Button id={props.id ? `${props.id}-point-${index + 1}` : undefined}
                  name={pointName(index)} label={String(index + 1)} size="sm" role="radio"
                  focusable={true} checked={active()} selected={active()}
                  variant={active() ? "default" : "secondary"} onClick={() => select(index)} />
              );
            }}
          </For>
        </row>
        <Show when={selectedName()}>
          <label id={props.id ? `${props.id}-selection` : undefined} role="status" name={selectedName()}>
            {selectedName()}
          </label>
        </Show>
      </Show>
    </column>
  );
}

/** UI Kit primitive for the `Bubble` component. */
export function Bubble(props: BubbleProps) {
  return (
    <column id={props.id} padding={10} radius={10} background={themes.dark.card} color={themes.dark.cardForeground}>
      {props.children ?? <label>{props.text}</label>}
    </column>
  );
}

/** Shows source text with optional syntax coloring and an explicit copy action. */
export function CodeBlock(props: CodeBlockProps): Element {
  const source = () => props.code ?? props.children;
  const highlighted = createMemo(() => {
    const text = source();
    const lines = props.highlightedLines;
    if (typeof text !== "string" || !Array.isArray(lines)) return undefined;
    const originalLines = text.split(/\r\n|\n|\r/);
    if (lines.length !== originalLines.length) return undefined;
    return lines.every((line, index) => Array.isArray(line)
      && line.every(token => typeof token?.text === "string")
      && line.map(token => token.text).join("") === originalLines[index]) ? lines : undefined;
  });
  const [result, setResult] = createSignal<{ text: string; ok: boolean }>();
  const copyStatus = () => {
    const last = result();
    if (!last || last.text !== source()) return undefined;
    return last.ok ? "Copied" : "Copy failed";
  };
  const contentId = () => props.id ? `${props.id}-content` : undefined;

  function copy() {
    const text = source();
    const write = props.onCopy;
    if (typeof text !== "string" || !write) return;
    try {
      setResult({ text, ok: write(text).ok === true });
    } catch {
      setResult({ text, ok: false });
    }
  }

  return (
    <column id={props.id} padding={10} radius={6} background={themes.dark.background} color={themes.dark.foreground} borderColor={themes.dark.border} borderWidth={1}>
      <Show when={typeof source() === "string" && props.onCopy}>
        <row align="center" gap={6}>
          <Button id={props.id ? `${props.id}-copy` : undefined} name="Copy code" label="Copy" size="sm" onClick={copy} />
          <Show when={copyStatus()}>
            <label id={props.id ? `${props.id}-copy-status` : undefined} role="status" name={copyStatus()}>{copyStatus()}</label>
          </Show>
        </row>
      </Show>
      <Show when={highlighted()} fallback={<label id={contentId()} fontSize={12}>{source()}</label>}>
        {lines => (
          <column id={contentId()} fontSize={12}>
            <For each={lines()}>
              {(line: readonly CodeToken[], index) => (
                <row id={props.id ? `${props.id}-line-${index() + 1}` : undefined} minHeight={16}>
                  <For each={line}>
                    {(token: CodeToken) => <label color={token.color}>{token.text}</label>}
                  </For>
                </row>
              )}
            </For>
          </column>
        )}
      </Show>
    </column>
  );
}

/** Presents trace steps and lets each step disclose its supplied details independently. */
export function Trace(props: TraceProps): Element {
  return (
    <column id={props.id} gap={4}>
      <For each={props.spans ?? []}>
        {(span: TraceSpan, index) => {
          const id = () => props.id ? `${props.id}-span-${span.id ?? index() + 1}` : span.id;
          const [expanded, expand] = createSignal(false);
          return (
            <column id={id()} gap={4}>
              <row gap={6} padding={4}>
                <label fontWeight="semibold">{span.name}</label>
                <label fontSize={11}>{span.status}</label>
                <Show when={span.details != null}>
                  <Button id={id() ? `${id()}-toggle` : undefined} name={`Details for ${span.name}`}
                    label="Details" size="sm" expanded={expanded()} onClick={() => expand(value => !value)} />
                </Show>
              </row>
              <Show when={span.description}>
                <label id={id() ? `${id()}-description` : undefined}>{span.description}</label>
              </Show>
              <Show when={expanded() && span.details != null}>
                <column id={id() ? `${id()}-details` : undefined} gap={4}>{span.details}</column>
              </Show>
            </column>
          );
        }}
      </For>
    </column>
  );
}

/** UI Kit primitive for the `Message` component. */
export function Message(props: MessageProps) {
  return (
    <column id={props.id} gap={4} padding={8}>
      <label fontSize={11} fontWeight="bold">{props.author || "Agent"}</label>
      <Bubble>{props.children ?? props.text}</Bubble>
    </column>
  );
}

/** A transcript that follows the latest message until the reader scrolls away. */
export function MessageScroller(props: ScrollAreaProps) {
  return (
    <scroll id={props.id} height={props.height || 240} width={props.width} data-message-scroller={true}>
      {props.children}
    </scroll>
  );
}

/** UI Kit primitive for the `Attachment` component. */
export function Attachment(props: AttachmentProps) {
  return (
    <row id={props.id} gap={6} align="center">
      <Show when={props.theme} fallback={
        <button size="sm" variant="outline" onClick={() => props.onPick?.()}>
          {props.label || "Attach File"}
        </button>
      }>
        <Button id={props.id ? props.id + "-pick" : undefined} theme={props.theme}
          size="sm" variant="outline" onClick={() => props.onPick?.()}>
          {props.label || "Attach File"}
        </Button>
      </Show>
      <Show when={props.fileName}>
        <label id={props.id ? props.id + "-name" : undefined} fontSize={12}>{props.fileName}</label>
      </Show>
    </row>
  );
}
