import { createMemo, createSignal, createUniqueId, untrack } from "solid-js";
import { Button } from "./base.jsx";
import { resolveTheme } from "../tokens.js";
import { carouselOffset, carouselSnap, readCarouselDrag } from "./carousel-drag";

interface NavigationProps {
  id?: string | undefined;
  name?: string | undefined;
  theme?: string | undefined;
  locale?: "en" | "zh-CN" | undefined;
  disabled?: boolean | undefined;
  children?: unknown;
}
interface CarouselProps extends NavigationProps {
  items?: readonly unknown[] | undefined;
  index?: number | undefined;
  defaultIndex?: number | undefined;
  onIndexChange?: ((index: number) => void) | undefined;
}
interface PaginationProps extends NavigationProps {
  page?: number | undefined;
  defaultPage?: number | undefined;
  totalPages?: number | undefined;
  onPageChange?: ((page: number) => void) | undefined;
}

function navigation(props: NavigationProps, first: 0 | 1, count: () => number, initial: () => number | undefined,
  controlled: () => number | undefined, notify: () => ((value: number) => void) | undefined) {
  const fallback = createUniqueId();
  const id = () => props.id ?? (first ? "pagination-" : "carousel-") + fallback;
  const [local, setLocal] = createSignal(untrack(initial) ?? first);
  const zh = () => props.locale === "zh-CN";
  const size = createMemo(() => {
    const value = count();
    return Number.isSafeInteger(value) && value >= 0 ? value : undefined;
  });
  const requested = () => controlled() ?? local();
  const invalid = () => size() === undefined || !Number.isSafeInteger(requested());
  const active = createMemo(() => {
    const length = size();
    if (!length || invalid()) return;
    // Clamp after a collection shrinks without calling the application during render.
    return Math.max(first, Math.min(first + length - 1, requested()));
  });
  function destination(step: 1 | -1) {
    const current = active();
    if (props.disabled || current === undefined || (controlled() !== undefined && !notify())) return;
    const next = current + step;
    return next >= first && next - first < (size() ?? 0) ? next : undefined;
  }
  function move(step: 1 | -1) {
    const next = destination(step);
    if (next === undefined) return;
    if (controlled() === undefined) setLocal(next);
    notify()?.(next);
  }
  return { id, zh, size, active, move, destination, invalid };
}

function Step(props: {
  state: ReturnType<typeof navigation>;
  options: NavigationProps;
  step: -1 | 1;
  names: [string, string];
}) {
  const state = props.state;
  const forward = props.step > 0;
  return (
    <Button id={state.id() + (forward ? "-next" : "-prev")}
      name={props.names[state.zh() ? 1 : 0]}
      label={state.zh() ? props.names[1] : forward ? "Next" : "Prev"}
      variant="secondary" theme={props.options.theme} size="sm"
      disabled={state.destination(props.step) === undefined} onClick={() => state.move(props.step)} />
  );
}

/** Paging is one-based. Supply page and onPageChange together to own the selection. */
export function Pagination(props: PaginationProps) {
  const state = navigation(props, 1, () => props.totalPages ?? 1, () => props.defaultPage,
    () => props.page, () => props.onPageChange);
  const status = () => {
    const page = state.active();
    if (state.invalid()) return state.zh() ? "页码无效" : "Invalid page";
    if (page === undefined) return state.zh() ? "暂无页面" : "No pages";
    return (state.zh() ? "第 " : "Page ") + page + " / " + state.size() + (state.zh() ? " 页" : "");
  };
  return (
    <row id={state.id()} role="navigation" name={props.name ?? (state.zh() ? "分页" : "Pagination")}
      align="center" gap={6}>
      <Step state={state} options={props} step={-1} names={["Previous page", "上一页"]} />
      <label id={state.id() + "-status"} color={props.theme ? resolveTheme(props.theme).foreground : undefined}>{status()}</label>
      <Step state={state} options={props} step={1} names={["Next page", "下一页"]} />
    </row>
  );
}

/** Carousel positions are zero-based. Only the current item is mounted. */
export function Carousel(props: CarouselProps) {
  const items = createMemo(() => props.items ?? []);
  const state = navigation(props, 0, () => items().length, () => props.defaultIndex,
    () => props.index, () => props.onIndexChange);
  const content = () => {
    const index = state.active();
    if (state.invalid()) return <label>{state.zh() ? "位置无效" : "Invalid slide"}</label>;
    return index === undefined ? <label>{state.zh() ? "暂无内容" : "No slides"}</label> : items()[index];
  };
  const position = () => {
    const index = state.active();
    if (index === undefined) return undefined;
    return (state.zh() ? "第 " : "Slide ") + (index + 1) + " / " + state.size() + (state.zh() ? " 项" : "");
  };
  const dragTarget = createMemo(() => ({
    id: state.id(),
    index: state.active(),
    items: items(),
    previous: state.destination(-1) !== undefined,
    next: state.destination(1) !== undefined,
  }));
  const [dragging, setDragging] = createSignal<{
    gesture: string;
    target: ReturnType<typeof dragTarget>;
    offset: number;
  }>();
  const preview = () => {
    const drag = dragging();
    if (!drag || drag.target !== dragTarget() || drag.offset === 0) return;
    return { translateX: drag.offset };
  };
  function drag(event: { value?: unknown; phase?: string }) {
    if (event.phase === "bubble") return;
    const sample = readCarouselDrag(event.value);
    if (!sample) return;
    const target = dragTarget();
    if (sample.phase === "start") {
      setDragging(target.previous || target.next ? { gesture: sample.gesture, target, offset: 0 } : undefined);
      return;
    }
    const pending = dragging();
    if (!pending || pending.gesture !== sample.gesture || pending.target !== target) return;
    if (sample.phase === "move") {
      setDragging({ ...pending, offset: carouselOffset(sample, target.previous, target.next) });
      return;
    }
    setDragging(undefined);
    if (sample.phase === "end") {
      const next = carouselSnap(sample, target.previous, target.next);
      if (next !== undefined) state.move(next);
    }
  }
  return (
    <row id={state.id()} name={props.name ?? (state.zh() ? "轮播" : "Carousel")}
      disabled={props.disabled} align="center" gap={8}>
      <Step state={state} options={props} step={-1} names={["Previous slide", "上一项"]} />
      <panel id={state.id() + "-content"} flex={1} minWidth={0} name={position()} clip={true}
        data-drag-axis={dragTarget().previous || dragTarget().next ? "horizontal" : undefined} onDrag={drag}>
        <panel minWidth={0} transform2d={preview()}>{content()}</panel>
      </panel>
      <Step state={state} options={props} step={1} names={["Next slide", "下一项"]} />
    </row>
  );
}
