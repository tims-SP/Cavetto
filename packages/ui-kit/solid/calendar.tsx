import { createEffect, createMemo, createSignal, createUniqueId, For, untrack } from "solid-js";
import { resolveButtonRecipe, resolveTheme } from "../tokens.js";
import { Button } from "./base.jsx";
import { Dialog } from "./overlays.jsx";

/** Civil dates are numeric, Gregorian and local to the user. Months start at one. */
interface Month { year: number; month: number; }
interface CivilDate extends Month { day: number; }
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

function calendarState(props: DateProps, dayValue: () => number | null | undefined,
  onDay: () => ((day: number) => void) | undefined) {
  const now = new Date();
  const initial = untrack(() => props.date === undefined ? props.defaultDate : props.date);
  const first = initial ? checkedDate(initial) : null;
  const origin = first
    ? { year: first.year, month: first.month }
    : { year: now.getFullYear(), month: now.getMonth() + 1 };
  const [cursor, setCursor] = createSignal<Month>(origin);
  const [legacyPage, setLegacyPage] = createSignal<Month>(origin);
  const [local, setLocal] = createSignal(first);
  const controlledPage = () => props.year !== undefined || props.month !== undefined;
  // A parent may echo a newly allocated month after each selection. Keeping
  // the current rows preserves the active cell, focus ring and pending input.
  const page = createMemo(() => controlledPage() ? checkedMonth(props.year, props.month) : cursor(),
    { equals: sameMonth });
  const selected = createMemo(() => {
    if (props.date !== undefined) return props.date ? checkedDate(props.date) : null;
    const day = dayValue();
    if (day === undefined) return local();
    // Paging (including a cancelled DatePicker) must never select that day in a new month.
    const month = controlledPage() ? page() : legacyPage();
    return day && Number.isInteger(day) && day > 0 && day <= daysIn(month) ? { ...month, day } : null;
  });
  const disabled = () => !!props.disabled || (props.date !== undefined
    ? !props.onDateChange : dayValue() !== undefined && !onDay() && !props.onDateChange);
  const blocked = (date: CivilDate) => disabled() || !!props.isDateDisabled?.({ ...date });
  const canPage = (delta: number) => !props.disabled && (!controlledPage() || !!props.onMonthChange)
    && !!offset(page(), delta);
  function move(delta: number) {
    const next = offset(page(), delta);
    if (!next || !canPage(delta)) return;
    if (!controlledPage()) setCursor(next);
    props.onMonthChange?.(next.year, next.month);
  }
  function choose(date: CivilDate) {
    if (!sameMonth(date, page()) || blocked(date)) return false;
    if (props.date === undefined) {
      if (dayValue() === undefined) setLocal({ ...date });
      else if (!controlledPage()) setLegacyPage({ year: date.year, month: date.month });
    }
    props.onDateChange?.({ ...date });
    onDay()?.(date.day);
    return true;
  }
  function restore() {
    const date = selected();
    if (date && !controlledPage()) setCursor({ year: date.year, month: date.month });
  }
  return { page, selected, disabled, blocked, canPage, move, choose, restore };
}

interface GridProps {
  options: CalendarProps;
  state: ReturnType<typeof calendarState>;
  id: string;
  onPick?: (() => void) | undefined;
}

function DayButton(props: GridProps & { date: CivilDate }) {
  const state = props.state;
  const selected = createMemo(() => {
    const current = state.selected();
    return !!current && sameMonth(current, props.date) && current.day === props.date.day;
  });
  const recipe = createMemo(() => resolveButtonRecipe({
    theme: props.options.theme, size: "sm", variant: selected() ? "default" : "ghost",
  }));
  return (
    <button id={props.id + "-day-" + props.date.day} name={iso(props.date)} role="gridcell"
      width={34} height={32} fontSize={14} radius={recipe().radius}
      selected={selected()} autoFocus={!!props.onPick && selected()} disabled={state.blocked(props.date)}
      theme={props.options.theme} background={recipe().background} color={recipe().color}
      stateRecipes={recipe().stateRecipes}
      onClick={() => { if (state.choose(props.date)) props.onPick?.(); }}>
      {String(props.date.day)}
    </button>
  );
}

function MonthGrid(props: GridProps) {
  const options = props.options;
  const state = props.state;
  const colors = () => resolveTheme(options.theme);
  const zh = () => options.locale === "zh-CN";
  const start = () => options.weekStartsOn ?? (zh() ? 1 : 0);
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
  return (
    <column id={props.id} gap={6} padding={8} width={268}
      borderColor={colors().border} borderWidth={1} radius={8}
      background={colors().card} color={colors().cardForeground}>
      <row align="center" justify="between">
        <Button id={props.id + "-prev"} name={zh() ? "上个月" : "Previous month"}
          variant="secondary" theme={options.theme} size="sm" label="‹"
          disabled={!state.canPage(-1)} onClick={() => state.move(-1)} />
        <label id={props.id + "-month"} fontWeight="semibold">{title()}</label>
        <Button id={props.id + "-next"} name={zh() ? "下个月" : "Next month"}
          variant="secondary" theme={options.theme} size="sm" label="›"
          disabled={!state.canPage(1)} onClick={() => state.move(1)} />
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
              ? <DayButton options={options} state={state} id={props.id} date={cell.date} onPick={props.onPick} />
              : <column width={34} height={32} role="gridcell" />
            }</For>
          </row>
        }</For>
      </column>
    </column>
  );
}

/** A month grid with a civil date selection and optional controlled navigation. */
export function Calendar(props: CalendarProps) {
  const id = createUniqueId();
  const state = calendarState(props, () => props.selectedDay, () => props.onSelectDay);
  return <MonthGrid id={props.id ?? "calendar-" + id} options={props} state={state} />;
}

/** Choose a date in a modal. Escape and cancellation never select a day. */
export function DatePicker(props: DatePickerProps) {
  const fallback = createUniqueId();
  const id = () => props.id ?? "datepicker-" + fallback;
  const [open, setOpen] = createSignal(false);
  const state = calendarState(props, () => props.value, () => props.onChange);
  const title = () => props.name || (props.locale === "zh-CN" ? "选择日期" : "Pick a date");
  const display = () => {
    const current = state.selected();
    return current ? iso(current) : title();
  };
  createEffect(state.disabled, value => { if (value) setOpen(false); });
  return (
    <Dialog id={id() + "-dialog"} title={title()} theme={props.theme}
      open={open() && !state.disabled()} onOpenChange={setOpen}
      trigger={
        <Button id={id()} name={state.selected() ? title() + " " + display() : title()} label={display()}
          theme={props.theme} variant="outline" disabled={state.disabled()} expanded={open()}
          onClick={() => { state.restore(); setOpen(true); }} />
      }>
      <MonthGrid id={id() + "-calendar"} options={props} state={state} onPick={() => setOpen(false)} />
      <Button id={id() + "-cancel"} variant="secondary" theme={props.theme}
        label={props.locale === "zh-CN" ? "取消" : "Cancel"} onClick={() => setOpen(false)} />
    </Dialog>
  );
}
