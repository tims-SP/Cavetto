import { createEffect, createMemo, createSignal, createUniqueId, For, Show, untrack } from "solid-js";
import { liveChoice } from "./control";
import { resolveButtonRecipe, resolveTheme } from "../tokens.js";
import { Button } from "./base.jsx";
import { Dialog } from "./overlays.jsx";

/** Civil dates are numeric, Gregorian and local to the user. Months start at one. */
interface Month { year: number; month: number; }
interface CivilDate extends Month { day: number; }
interface CivilDateRange { start: CivilDate; end: CivilDate; }
interface DateProps {
  id?: string | undefined;
  theme?: string | undefined;
  name?: string | undefined;
  locale?: "en" | "zh-CN" | undefined;
  weekStartsOn?: 0 | 1 | 2 | 3 | 4 | 5 | 6 | undefined;
  disabled?: boolean | undefined;
  isDateDisabled?: ((date: CivilDate) => boolean) | undefined;
  /** Supply both year and month to control the visible page. */
  year?: number | undefined;
  month?: number | undefined;
  onMonthChange?: ((year: number, month: number) => void) | undefined;
  /** Null is an explicit empty selection. Omit date for local selection. */
  date?: CivilDate | null | undefined;
  defaultDate?: CivilDate | undefined;
  onDateChange?: ((date: CivilDate) => void) | undefined;
  /** Range mode selects two inclusive civil dates. Single date is the default. */
  mode?: "single" | "range" | undefined;
  /** Null is an explicit empty range. Omit range for local selection. */
  range?: CivilDateRange | null | undefined;
  defaultRange?: CivilDateRange | undefined;
  onRangeChange?: ((range: CivilDateRange) => void) | undefined;
  children?: unknown;
}

interface CalendarProps extends DateProps {
  monthLabel?: string | undefined;
  /** Day-only compatibility for a caller managing a single month. */
  selectedDay?: number | null | undefined;
  onSelectDay?: ((day: number) => void) | undefined;
}

interface DatePickerProps extends DateProps {
  value?: number | null | undefined;
  onChange?: ((value: number) => void) | undefined;
}

const MONTHS = ["January", "February", "March", "April", "May", "June", "July",
  "August", "September", "October", "November", "December"];
const EN_DAYS = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];
const ZH_DAYS = ["日", "一", "二", "三", "四", "五", "六"];

function checkedMonth(year: number | undefined, month: number | undefined): Month {
  if (!year || !month || !Number.isInteger(year) || !Number.isInteger(month)
    || year < 1 || year > 9999 || month < 1 || month > 12) {
    throw new RangeError("Calendar needs a year (1–9999) and month (1–12)");
  }
  return { year, month };
}

function daysIn({ year, month }: Month) {
  if (month !== 2) return [4, 6, 9, 11].includes(month) ? 30 : 31;
  return year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0) ? 29 : 28;
}

function checkedDate(input: CivilDate): CivilDate {
  const month = checkedMonth(input.year, input.month);
  if (!Number.isInteger(input.day) || input.day < 1 || input.day > daysIn(month)) {
    throw new RangeError("Calendar day outside its month");
  }
  return { ...month, day: input.day };
}

function offset(page: Month, delta: number): Month | undefined {
  const index = (page.year - 1) * 12 + page.month - 1 + delta;
  if (index < 0 || index >= 12 * 9999) return undefined;
  return { year: 1 + Math.floor(index / 12), month: index % 12 + 1 };
}

function iso({ year, month, day }: CivilDate) {
  return [String(year).padStart(4, "0"), String(month).padStart(2, "0"), String(day).padStart(2, "0")].join("-");
}

function sameMonth(a: Month, b: Month) {
  return a.year === b.year && a.month === b.month;
}

function compareDates(left: CivilDate, right: CivilDate) {
  return left.year - right.year || left.month - right.month || left.day - right.day;
}

function checkedRange(input: CivilDateRange): CivilDateRange {
  const start = checkedDate(input.start);
  const end = checkedDate(input.end);
  if (compareDates(start, end) > 0) throw new RangeError("Calendar range starts after it ends");
  return { start, end };
}

function sameRange(left: CivilDateRange | null, right: CivilDateRange | null) {
  if (!left || !right) return left === right;
  return compareDates(left.start, right.start) === 0 && compareDates(left.end, right.end) === 0;
}

function hasDisabledDate({ start, end }: CivilDateRange, blocked: (date: CivilDate) => boolean) {
  // Walk civil days without involving local time zones or overflowing year 9999.
  let month: Month = start;
  let firstDay = start.day;
  for (;;) {
    const finalMonth = sameMonth(month, end);
    const lastDay = finalMonth ? end.day : daysIn(month);
    for (let day = firstDay; day <= lastDay; day++) {
      if (blocked({ year: month.year, month: month.month, day })) return true;
    }
    if (finalMonth) return false;
    const next = offset(month, 1);
    if (!next) return true;
    month = next;
    firstDay = 1;
  }
}

function monthRows(page: Month, start: number) {
  // Avoid local-midnight DST transitions and the year-1900 offset for years 1–99.
  const first = new Date(0);
  first.setUTCFullYear(page.year, page.month - 1, 1);
  const leading = (first.getUTCDay() - start + 7) % 7;
  const count = daysIn(page);
  return Array.from({ length: 6 }, (_, row) =>
    Array.from({ length: 7 }, (_, col) => {
      const day = 1 + 7 * row + col - leading;
      return { date: day >= 1 && day <= count ? { ...page, day } : undefined };
    }));
}

function calendarState(props: DateProps, dayScope: "page" | "selection",
  dayValue: () => number | null | undefined, onDay: () => ((day: number) => void) | undefined,
  pickerOpen?: () => boolean) {
  const gridActive = () => !pickerOpen || pickerOpen();
  const now = new Date();
  const rangeMode = () => props.mode === "range";
  // A mode change can reveal either local value without remounting the control.
  const localRangeStart = untrack(() => props.range === undefined && props.defaultRange
    ? checkedRange(props.defaultRange) : null);
  const [localRange, setLocalRange] = createSignal(localRangeStart);
  const [anchor, setAnchor] = createSignal<CivilDate | null>(null);
  const [rangeBlocked, setRangeBlocked] = createSignal(false);
  const selectedRange = createMemo(() => {
    if (!rangeMode()) return null;
    if (props.range === undefined) return localRange();
    return props.range ? checkedRange(props.range) : null;
  }, { equals: sameRange });
  const initial = untrack(() => props.date === undefined ? props.defaultDate : props.date);
  const single = initial ? checkedDate(initial) : null;
  function clearDraft() {
    setAnchor(null);
    setRangeBlocked(false);
  }
  const monthOf = (date: CivilDate | null | undefined): Month => date
    ? { year: date.year, month: date.month }
    : { year: now.getFullYear(), month: now.getMonth() + 1 };
  const singleOrigin = monthOf(single);
  const rangeOrigin = monthOf(untrack(() => selectedRange()?.start));
  const origin = () => rangeMode() ? rangeOrigin : singleOrigin;
  const [cursor, setCursor] = createSignal<Month>(untrack(origin));
  const [local, setLocal] = createSignal(single);
  const controlledPage = () => props.year !== undefined || props.month !== undefined;
  // A parent may echo a newly allocated month after each selection. Keeping
  // the current rows preserves the active cell, focus ring and pending input.
  const page = createMemo(() => controlledPage() ? checkedMonth(props.year, props.month) : cursor(),
    { equals: sameMonth });
  // Only Calendar's single-month selectedDay is relative to the current page.
  const followsPage = () => dayScope === "page" && controlledPage();
  // A day-only callback can be accepted later. Keep the old month until
  // that day arrives, and retire the request on any other selection.
  const legacyDay = createMemo(() =>
    rangeMode() || props.date !== undefined || followsPage() ? undefined : dayValue());
  const [legacy, setLegacy] = createSignal<{
    month: Month; day: number | null | undefined; requested?: CivilDate;
  }>(previous => {
    const day = legacyDay();
    // Hiding a still-supplied day preserves its month. Withdrawing the
    // value retires it, even when a range or full date is currently visible.
    if (previous && (day === undefined || day === previous.day)) {
      const retained = day !== undefined || dayValue() === previous.day;
      return { month: previous.month, day: retained ? previous.day : undefined };
    }
    const requested = previous?.requested;
    if (requested && day === requested.day) return { month: monthOf(requested), day };
    // Read the owner's page only when a new day arrives, never on page changes alone.
    const month = untrack(() => controlledPage() ? page() : previous?.month ?? singleOrigin);
    return { month, day };
  });
  const selected = createMemo(() => {
    if (rangeMode()) return anchor() ?? selectedRange()?.start ?? null;
    if (props.date !== undefined) return props.date ? checkedDate(props.date) : null;
    const day = dayValue();
    if (day === undefined) return local();
    // Paging (including a cancelled DatePicker) must never select that day in a new month.
    const month = followsPage() ? page() : legacy().month;
    return day && Number.isInteger(day) && day > 0 && day <= daysIn(month) ? { ...month, day } : null;
  });
  const disabled = () => {
    if (props.disabled) return true;
    if (rangeMode()) return props.range !== undefined && !props.onRangeChange;
    if (props.date !== undefined) return !props.onDateChange;
    return dayValue() !== undefined && !onDay() && !props.onDateChange;
  };
  const blocked = (date: CivilDate) => disabled() || !!props.isDateDisabled?.({ ...date });
  // A controlled page update can refresh all props without changing the range.
  // Retire an unavailable start so that the next enabled day can start a new draft.
  createEffect(() => {
    const start = anchor();
    return { mode: rangeMode(), range: selectedRange(), unavailable: start && blocked(start) };
  }, (next, previous) => {
    if (next.unavailable || next.mode !== previous?.mode || next.range !== previous?.range) clearDraft();
  });
  const canPage = (delta: number) => !props.disabled && (!controlledPage() || !!props.onMonthChange)
    && !!offset(page(), delta);
  function move(delta: number) {
    if (!gridActive()) return;
    const next = offset(page(), delta);
    if (!next || !canPage(delta)) return;
    if (!controlledPage()) setCursor(next);
    props.onMonthChange?.(next.year, next.month);
  }
  function chooseRange(date: CivilDate) {
    const start = anchor();
    if (!start) {
      setAnchor({ ...date });
      return false;
    }
    const range = compareDates(start, date) <= 0
      ? { start, end: date } : { start: date, end: start };
    const isDisabled = props.isDateDisabled;
    if (isDisabled && hasDisabledDate(range, isDisabled)) {
      setRangeBlocked(true);
      return false;
    }
    clearDraft();
    if (props.range === undefined) setLocalRange(range);
    props.onRangeChange?.({ start: { ...range.start }, end: { ...range.end } });
    return true;
  }
  function choose(date: CivilDate) {
    if (!gridActive() || !sameMonth(date, page()) || blocked(date)) return false;
    if (rangeMode()) return chooseRange(date);
    if (props.date === undefined) {
      const day = dayValue();
      if (day === undefined) setLocal({ ...date });
      else if (!followsPage()) {
        setLegacy(day === date.day ? { month: monthOf(date), day } : { ...legacy(), requested: { ...date } });
      }
    }
    props.onDateChange?.({ ...date });
    onDay()?.(date.day);
    return true;
  }
  function isSelected(date: CivilDate) {
    const active = selected();
    const range = rangeMode() && !anchor() ? selectedRange() : null;
    if (range) return compareDates(range.start, date) <= 0 && compareDates(date, range.end) <= 0;
    return active !== null && compareDates(active, date) === 0;
  }
  function restore() {
    clearDraft();
    const date = selected();
    if (!controlledPage()) setCursor(date ? monthOf(date) : origin());
  }
  return { page, selected, selectedRange, isSelected, disabled, blocked, canPage, move, choose, restore,
    clearDraft, rangeBlocked };

}

interface GridProps {
  options: CalendarProps;
  state: ReturnType<typeof calendarState>;
  id: string;
  onPick?: (() => void) | undefined;
}

function DayButton(props: GridProps & { date: CivilDate; autoFocus: boolean }) {
  const state = props.state;
  const current = liveChoice(() => props.date);
  const selected = createMemo(() => state.isSelected(props.date));
  const recipe = createMemo(() => resolveButtonRecipe({
    theme: props.options.theme, size: "sm", variant: selected() ? "default" : "ghost",
  }));
  return (
    <button id={props.id + "-day-" + props.date.day} name={iso(props.date)} role="gridcell"
      width={34} height={32} fontSize={14} radius={recipe().radius}
      selected={selected()} autoFocus={props.autoFocus} disabled={state.blocked(props.date)}
      theme={props.options.theme} background={recipe().background} color={recipe().color}
      stateRecipes={recipe().stateRecipes}
      onClick={(event: unknown) => {
        const date = current(event);
        if (date && state.choose(date)) props.onPick?.();
      }}>
      {String(props.date.day)}
    </button>
  );
}

function MonthGrid(props: GridProps) {
  const options = props.options;
  const state = props.state;
  const current = liveChoice(() => state);
  const colors = () => resolveTheme(options.theme);
  const zh = () => options.locale === "zh-CN";
  const start = createMemo(() => options.weekStartsOn ?? (zh() ? 1 : 0));
  const headers = createMemo(() => {
    const first = start();
    if (!Number.isInteger(first) || first < 0 || first > 6) throw new RangeError("Invalid weekStartsOn");
    const week = zh() ? ZH_DAYS : EN_DAYS;
    return [...week.slice(first), ...week.slice(0, first)];
  });
  const title = createMemo(() => {
    const { year, month } = state.page();
    return options.monthLabel || (zh() ? year + "年" + month + "月" : MONTHS[month - 1] + " " + year);
  });
  const rows = createMemo(() => monthRows(state.page(), start()));
  const focusDay = createMemo(() => {
    if (!props.onPick) return;
    const active = state.selected();
    if (active && sameMonth(active, state.page()) && !state.blocked(active)) return active.day;
    // Let the picker open on the grid even when the current selection is unavailable.
    return rows().flat().find(cell => cell.date && !state.blocked(cell.date))?.date?.day;
  });
  return (
    <column id={props.id} gap={6} padding={8} width={268}
      borderColor={colors().border} borderWidth={1} radius={8}
      background={colors().card} color={colors().cardForeground}>
      <row align="center" justify="between">
        <Button id={props.id + "-prev"} name={zh() ? "上个月" : "Previous month"}
          variant="secondary" theme={options.theme} size="sm" label="‹"
          disabled={!state.canPage(-1)} onClick={() => current()?.move(-1)} />
        <label id={props.id + "-month"} fontWeight="semibold">{title()}</label>
        <Button id={props.id + "-next"} name={zh() ? "下个月" : "Next month"}
          variant="secondary" theme={options.theme} size="sm" label="›"
          disabled={!state.canPage(1)} onClick={() => current()?.move(1)} />
      </row>
      <row gap={2}>
        <For each={headers()}>{(label: string) =>
          <column width={34} align="center"><label fontSize={13}>{label}</label></column>
        }</For>
      </row>
      <column id={props.id + "-grid"} name={options.name || title()} role="grid" gap={2}>
        <For each={rows()}>{week =>
          <row gap={2} role="row">
            <For each={week}>{cell => cell.date
              ? <DayButton options={options} state={state} id={props.id} date={cell.date}
                  autoFocus={focusDay() === cell.date.day} onPick={props.onPick} />
              : <column width={34} height={32} role="gridcell" />
            }</For>
          </row>
        }</For>
      </column>
      <Show when={state.rangeBlocked()}>
        <label id={props.id + "-range-unavailable"} role="status">
          {zh() ? "所选日期范围包含不可用日期。" : "This range includes unavailable dates."}
        </label>
      </Show>
    </column>
  );
}

/** A month grid with a civil date selection and optional controlled navigation. */
export function Calendar(props: CalendarProps) {
  const id = createUniqueId();
  const state = calendarState(props, "page", () => props.selectedDay, () => props.onSelectDay);
  return <MonthGrid id={props.id ?? "calendar-" + id} options={props} state={state} />;
}

/** Choose a date in a modal. Escape and cancellation never select a day. */
export function DatePicker(props: DatePickerProps) {
  const fallback = createUniqueId();
  const id = () => props.id ?? "datepicker-" + fallback;
  const [open, setOpen] = createSignal(false);
  const state = calendarState(props, "selection", () => props.value, () => props.onChange, open);
  const title = () => {
    const zh = props.locale === "zh-CN";
    return props.name || (props.mode === "range"
      ? (zh ? "选择日期范围" : "Pick a date range") : (zh ? "选择日期" : "Pick a date"));
  };
  const display = () => {
    if (props.mode === "range") {
      const range = state.selectedRange();
      return range ? `${iso(range.start)} – ${iso(range.end)}` : title();
    }
    const current = state.selected();
    return current ? iso(current) : title();
  };
  function close() {
    state.clearDraft();
    setOpen(false);
  }
  createEffect(state.disabled, value => { if (value) close(); });
  return (
    <Dialog id={id() + "-dialog"} title={title()} theme={props.theme}
      open={open() && !state.disabled()} onOpenChange={value => value ? setOpen(true) : close()}
      trigger={
        <Button id={id()} name={display() === title() ? title() : title() + " " + display()} label={display()}
          theme={props.theme} variant="outline" disabled={state.disabled()} expanded={open()}
          onClick={() => { state.restore(); setOpen(true); }} />
      }>
      <MonthGrid id={id() + "-calendar"} options={props} state={state} onPick={close} />
      <Button id={id() + "-cancel"} variant="secondary" theme={props.theme}
        label={props.locale === "zh-CN" ? "取消" : "Cancel"} onClick={close} />
    </Dialog>
  );
}
