import { createMemo, For, Show } from "solid-js";
import { themes } from "../tokens.js";

interface BaseProps { id?: string | undefined; children?: unknown; }
interface ScrollAreaProps extends BaseProps { height?: number | string | undefined; width?: number | string | undefined; }
interface SidebarProps extends BaseProps { collapsed?: boolean | undefined; width?: number | undefined; }
interface CarouselProps extends BaseProps { items?: unknown[] | undefined; index?: number | undefined; onIndexChange?: ((index: number) => void) | undefined; }
interface ResizableProps extends BaseProps { split?: number | undefined; left?: unknown; right?: unknown; }
interface TableColumn { header: string; key: string; }
type TableRow = Record<string, unknown>;
interface TableProps extends BaseProps { columns?: TableColumn[] | undefined; rows?: TableRow[] | undefined; }
interface DataTableProps extends TableProps { onSort?: ((key: string) => void) | undefined; }
interface CalendarProps extends BaseProps { monthLabel?: string | undefined; selectedDay?: number | undefined; onSelectDay?: ((day: number) => void) | undefined; }
interface DatePickerProps extends BaseProps { value?: number | undefined; onChange?: ((value: number) => void) | undefined; }
interface PaginationProps extends BaseProps { page?: number | undefined; totalPages?: number | undefined; onPageChange?: ((page: number) => void) | undefined; }
interface ChartProps extends BaseProps { values?: number[] | undefined; }
interface BubbleProps extends BaseProps { text?: unknown; }
interface CodeBlockProps extends BaseProps { code?: unknown; }
interface TraceSpan { name: string; status: string; }
interface TraceProps extends BaseProps { spans?: TraceSpan[] | undefined; }
interface MessageProps extends BaseProps { author?: unknown; text?: unknown; }
interface AttachmentProps extends BaseProps { label?: unknown; fileName?: unknown; onPick?: (() => unknown) | undefined; }

export function ScrollArea(props: ScrollAreaProps) {
  return (
    <scroll id={props.id} height={props.height || 240} width={props.width}>
      {props.children}
    </scroll>
  );
}

export function Sidebar(props: SidebarProps) {
  return (
    <column id={props.id} width={props.collapsed ? 56 : props.width || 220} background={themes.dark.card} padding={8} gap={6}>
      {props.children}
    </column>
  );
}

export function Carousel(props: CarouselProps) {
  const items = () => props.items || [];
  const idx = () => Math.max(0, Math.min(items().length - 1, props.index ?? 0));
  return (
    <row id={props.id} gap={8} align="center">
      <button size="sm" onClick={() => props.onIndexChange?.(Math.max(0, idx() - 1))}>Prev</button>
      <panel flex={1}>{items()[idx()]}</panel>
      <button size="sm" onClick={() => props.onIndexChange?.(Math.min(items().length - 1, idx() + 1))}>Next</button>
    </row>
  );
}

export function Resizable(props: ResizableProps) {
  return (
    <row id={props.id} gap={4}>
      <panel flex={props.split ?? 1}>{props.left}</panel>
      <divider />
      <panel flex={1}>{props.right}</panel>
    </row>
  );
}

export function Table(props: TableProps) {
  const cols = () => props.columns || [];
  const rows = () => props.rows || [];
  return (
    <column id={props.id} role="table" borderColor={themes.dark.border} borderWidth={1} radius={6}>
      <row background={themes.dark.secondary} padding={6} gap={8}>
        <For each={cols()}>
          {(c: TableColumn) => <label fontWeight="bold" flex={1}>{c.header}</label>}
        </For>
      </row>
      <For each={rows()}>
        {(r: TableRow) => (
          <row padding={6} gap={8}>
            <For each={cols()}>
              {(c: TableColumn) => <label flex={1}>{String(r[c.key] ?? "")}</label>}
            </For>
          </row>
        )}
      </For>
    </column>
  );
}

export function DataTable(props: DataTableProps) {
  const cols = () => props.columns || [];
  const rows = () => props.rows || [];
  return (
    <column id={props.id} role="grid" gap={4}>
      <row background={themes.dark.secondary} padding={6} gap={8}>
        <For each={cols()}>
          {(c: TableColumn) => (
            <button variant="ghost" size="sm" onClick={() => props.onSort?.(c.key)}>{c.header}</button>
          )}
        </For>
      </row>
      <virtual_list id={props.id ? `${props.id}-vlist` : undefined} itemCount={rows().length} itemHeight={28}>
        <For each={rows()}>
          {(r: TableRow, i: () => number) => (
            <row id={r.id ? String(r.id) : `row-${i()}`} padding={4} gap={8}>
              <For each={cols()}>
                {(c: TableColumn) => <label flex={1}>{String(r[c.key] ?? "")}</label>}
              </For>
            </row>
          )}
        </For>
      </virtual_list>
    </column>
  );
}

const WEEK_DAYS = [1, 2, 3, 4, 5, 6, 7];

export function Calendar(props: CalendarProps) {
  return (
    <column id={props.id} gap={4} padding={8} borderColor={themes.dark.border} borderWidth={1} radius={6}>
      <label fontWeight="semibold">{props.monthLabel || "December 2026"}</label>
      <row gap={2}>
        <For each={WEEK_DAYS}>
          {(d: number) => (
            <button size="sm" variant={props.selectedDay === d ? "default" : "outline"} onClick={() => props.onSelectDay?.(d)}>
              {String(d)}
            </button>
          )}
        </For>
      </row>
    </column>
  );
}

export function DatePicker(props: DatePickerProps) {
  return (
    <column id={props.id} gap={4}>
      <label>{props.value ? `Selected Day: ${props.value}` : "Pick a date"}</label>
      <Calendar selectedDay={props.value} onSelectDay={props.onChange} />
    </column>
  );
}

export function Pagination(props: PaginationProps) {
  const page = () => props.page ?? 1;
  return (
    <row id={props.id} role="navigation" gap={6}>
      <button size="sm" onClick={() => props.onPageChange?.(Math.max(1, page() - 1))}>Prev</button>
      <label>{`Page ${page()} / ${props.totalPages ?? 1}`}</label>
      <button size="sm" onClick={() => props.onPageChange?.(Math.min(props.totalPages ?? 1, page() + 1))}>Next</button>
    </row>
  );
}

export function Chart(props: ChartProps) {
  const values = () => props.values || [24, 52, 38, 76, 61];
  const cmds = createMemo(() =>
    values().map((v: number, i: number) => ({
      kind: "rect",
      x: 12 + i * 38,
      y: Math.max(8, 130 - v),
      w: 26,
      h: Math.min(122, v),
      color: { r: 0.51, g: 0.616, b: 0.537, a: 1.0 },
      radius: 4,
    }))
  );
  return <custom_paint id={props.id} paintCommands={cmds()} />;
}

export function Bubble(props: BubbleProps) {
  return (
    <column id={props.id} padding={10} radius={10} background={themes.dark.card}>
      {props.children ?? <label>{props.text}</label>}
    </column>
  );
}

export function CodeBlock(props: CodeBlockProps) {
  return (
    <column id={props.id} padding={10} radius={6} background={themes.dark.background} borderColor={themes.dark.border} borderWidth={1}>
      <label fontSize={12}>{props.code ?? props.children}</label>
    </column>
  );
}

export function Trace(props: TraceProps) {
  const spans = () => props.spans || [];
  return (
    <column id={props.id} gap={4}>
      <For each={spans()}>
        {(sp: TraceSpan) => (
          <row gap={6} padding={4}>
            <label fontWeight="semibold">{sp.name}</label>
            <label fontSize={11}>{sp.status}</label>
          </row>
        )}
      </For>
    </column>
  );
}

export function Message(props: MessageProps) {
  return (
    <column id={props.id} gap={4} padding={8}>
      <label fontSize={11} fontWeight="bold">{props.author || "Agent"}</label>
      <Bubble>{props.children ?? props.text}</Bubble>
    </column>
  );
}

export function MessageScroller(props: ScrollAreaProps) {
  return <scroll id={props.id} height={props.height || 240}>{props.children}</scroll>;
}

export function Attachment(props: AttachmentProps) {
  return (
    <row id={props.id} gap={6} align="center">
      <button size="sm" variant="outline" onClick={() => props.onPick?.()}>
        {props.label || "Attach File"}
      </button>
      <Show when={props.fileName}>
        <label fontSize={12}>{props.fileName}</label>
      </Show>
    </row>
  );
}
