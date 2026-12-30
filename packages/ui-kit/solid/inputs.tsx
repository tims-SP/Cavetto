import { createMemo, createSignal, For, Show } from "solid-js";
import { resolveTheme, scales } from "../tokens.js";
import { Button } from "./base.jsx";
import { choiceName, controlName, hasContent, liveChoice, type ControlProps } from "./control";

interface BaseProps { id?: string | undefined; children?: unknown; }
interface LabelProps extends BaseProps { text?: unknown; selectable?: boolean | undefined; }
interface FieldProps extends BaseProps { theme?: string; label?: unknown; description?: unknown; error?: unknown; }
interface TextInputProps extends BaseProps, ControlProps {
  testId?: string | undefined; value?: string | undefined;
  placeholder?: string | undefined; required?: boolean | undefined; readOnly?: boolean | undefined;
  invalid?: boolean | undefined; height?: number | undefined;
  onInput?: ((value: string) => void) | undefined; onChange?: ((value: string) => void) | undefined;
}
interface InputGroupProps extends BaseProps { theme?: string | undefined; prefix?: unknown; suffix?: unknown; }
interface CheckProps extends BaseProps, ControlProps {
  testId?: string | undefined; label?: unknown; checked?: boolean | undefined;
  onCheckedChange?: ((checked: boolean) => void) | undefined;
}
interface RadioOption { value: string; label: string; disabled?: boolean | undefined; }
interface ChoiceProps {
  id?: string | undefined; name?: string | undefined; theme?: string | undefined; disabled?: boolean | undefined;
  value?: string | undefined; onValueChange?: ((value: string) => void) | undefined;
}
interface RadioGroupProps extends ChoiceProps { options?: RadioOption[] | undefined; }
interface SliderProps extends ControlProps {
  id?: string | undefined; min?: number | string | undefined; max?: number | string | undefined;
  value?: number | string | undefined; step?: number | undefined; theme?: string | undefined;
  onValueChange?: ((value: number) => void) | undefined;
}
interface ToggleProps extends BaseProps, ControlProps { label?: unknown; pressed?: boolean | undefined; onPressedChange?: ((pressed: boolean) => void) | undefined; }
interface ToggleGroupProps extends ChoiceProps { items?: RadioOption[] | undefined; }
interface InputOTPProps extends ControlProps {
  id?: string | undefined; value?: string | undefined; placeholder?: string | undefined;
  maxLength?: number | undefined; onChange?: ((value: string) => void) | undefined;
}

/** UI Kit primitive for the `Label` component. */
export function Label(props: LabelProps) {
  return <label id={props.id} selectable={props.selectable} fontSize={scales.fontSize.sm} fontWeight="medium">{props.children ?? props.text}</label>;
}

/** UI Kit primitive for the `Field` component. */
export function Field(props: FieldProps) {
  const colors = () => resolveTheme(props.theme);
  return (
    <column id={props.id} gap={4} color={props.theme ? colors().foreground : undefined}>
      <Show when={hasContent(props.label)}>
        <Label>{props.label}</Label>
      </Show>
      {props.children}
      <Show when={hasContent(props.description)}>
        <label fontSize={11} color={colors().mutedForeground}>{props.description}</label>
      </Show>
      <Show when={hasContent(props.error)}>
        <label fontSize={11} color={colors().errorText}>{props.error}</label>
      </Show>
    </column>
  );
}

function textEvents(props: TextInputProps) {
  const writable = liveChoice(() => !props.disabled && !props.readOnly);
  function handler(key: "onInput" | "onChange") {
    return (event: { value?: string; text?: string }) => {
      const value = event.value ?? event.text;
      if (typeof value === "string" && writable(event)) props[key]?.(value);
    };
  }
  return { input: handler("onInput"), change: handler("onChange") };
}

/** UI Kit primitive for the `Input` component. */
export function Input(props: TextInputProps) {
  const events = textEvents(props);
  return (
    <input
      id={props.id}
      testId={props.testId}
      role="textbox"
      theme={props.theme}
      color={props.theme ? resolveTheme(props.theme).foreground : undefined}
      background={props.theme ? resolveTheme(props.theme).input : undefined}
      name={controlName(props.name) ?? controlName(props.placeholder)}
      description={props.description}
      autoFocus={props.autoFocus}
      focusable={props.focusable}
      tabIndex={props.tabIndex}
      onFocus={props.onFocus}
      onBlur={props.onBlur}
      required={!!props.required}
      value={props.value ?? ""}
      placeholder={props.placeholder ?? ""}
      disabled={!!props.disabled}
      readOnly={!!props.readOnly}
      invalid={!!props.invalid}
      height={props.height}
      onInput={events.input}
      onChange={events.change}
    />
  );
}

/** UI Kit primitive for the `Textarea` component. */
export function Textarea(props: TextInputProps) {
  const events = textEvents(props);
  return (
    <textarea
      id={props.id}
      testId={props.testId}
      role="textbox"
      theme={props.theme}
      color={props.theme ? resolveTheme(props.theme).foreground : undefined}
      background={props.theme ? resolveTheme(props.theme).input : undefined}
      name={controlName(props.name) ?? controlName(props.placeholder)}
      description={props.description}
      autoFocus={props.autoFocus}
      focusable={props.focusable}
      tabIndex={props.tabIndex}
      onFocus={props.onFocus}
      onBlur={props.onBlur}
      required={!!props.required}
      value={props.value ?? ""}
      placeholder={props.placeholder ?? ""}
      disabled={!!props.disabled}
      readOnly={!!props.readOnly}
      invalid={!!props.invalid}
      height={props.height || 80}
      onInput={events.input}
      onChange={events.change}
    />
  );
}

/** UI Kit primitive for the `InputGroup` component. */
export function InputGroup(props: InputGroupProps) {
  return (
    <row id={props.id} gap={4} borderColor={resolveTheme(props.theme).border} borderWidth={1} radius={6} padding={4}>
      <Show when={hasContent(props.prefix)}>
        <label>{props.prefix}</label>
      </Show>
      {props.children}
      <Show when={hasContent(props.suffix)}>
        <label>{props.suffix}</label>
      </Show>
    </row>
  );
}

function checkState(props: CheckProps) {
  const [local, setLocal] = createSignal(false);
  const checked = () => props.checked ?? local();
  const disabled = () => !!props.disabled || (props.checked !== undefined && !props.onCheckedChange);
  const current = liveChoice(checked);
  function change(event: unknown, requested?: boolean) {
    const value = current(event);
    if (value === undefined || disabled() || requested === value) return;
    const next = requested ?? !value;
    if (props.checked === undefined) setLocal(next);
    props.onCheckedChange?.(next);
  }
  return { checked, disabled, change };
}

/** UI Kit primitive for the `Checkbox` component. */
export function Checkbox(props: CheckProps) {
  const state = checkState(props);
  return (
    <checkbox
      id={props.id}
      testId={props.testId}
      role="checkbox"
      label={props.label}
      minHeight={32}
      theme={props.theme}
      color={props.theme ? resolveTheme(props.theme).foreground : undefined}
      name={controlName(props.name)}
      description={props.description}
      autoFocus={props.autoFocus}
      focusable={props.focusable}
      tabIndex={props.tabIndex}
      onFocus={props.onFocus}
      onBlur={props.onBlur}
      checked={state.checked()}
      disabled={state.disabled()}
      onChange={(ev: { checked?: boolean }) => state.change(ev, ev.checked)}
      onClick={(ev: unknown) => state.change(ev)}
    />
  );
}

/** UI Kit primitive for the `Switch` component. */
export function Switch(props: CheckProps) {
  const state = checkState(props);
  return (
    <switch
      id={props.id}
      testId={props.testId}
      role="switch"
      label={props.label}
      minHeight={32}
      theme={props.theme}
      color={props.theme ? resolveTheme(props.theme).foreground : undefined}
      name={controlName(props.name)}
      description={props.description}
      autoFocus={props.autoFocus}
      focusable={props.focusable}
      tabIndex={props.tabIndex}
      onFocus={props.onFocus}
      onBlur={props.onBlur}
      checked={state.checked()}
      disabled={state.disabled()}
      onChange={(ev: { checked?: boolean }) => state.change(ev, ev.checked)}
      onClick={(ev: unknown) => state.change(ev)}
    />
  );
}

/** One mutually exclusive choice. The host owns arrow keys and the group's Tab stop. */
function Choices(props: RadioGroupProps) {
  const [local, setLocal] = createSignal<string>();
  const value = () => props.value ?? local();
  const options = () => props.options ?? [];
  return (
    <For each={options()} keyed={option => option.value}>
      {(option, index) => {
        const current = liveChoice(option);
        const selected = () => value() === option().value;
        const disabled = () => props.disabled || option().disabled || (props.value !== undefined && !props.onValueChange);
        return (
          <Button id={props.id ? `${props.id}-${option().value}` : undefined}
            theme={props.theme} role="radio" size="sm"
            name={choiceName(option().label, option().value, index(), options().length)}
            checked={selected()} selected={selected()}
            disabled={disabled()}
            variant={selected() ? "default" : "secondary"}
            onClick={() => {
              const item = current();
              if (!item || disabled() || selected()) return;
              const next = item.value;
              if (props.value === undefined) setLocal(next);
              props.onValueChange?.(next);
            }}>
            {(selected() ? "● " : "○ ") + option().label}
          </Button>
        );
      }}
    </For>
  );
}

/** UI Kit primitive for the `RadioGroup` component. */
export function RadioGroup(props: RadioGroupProps) {
  return (
    <column id={props.id} role="radiogroup" name={props.name} gap={4}>
      <Choices {...props} />
    </column>
  );
}

function numeric(value: string | number): number {
  if (typeof value === "string" && !value.trim()) return Number.NaN;
  return Number(value);
}

function decimalPlaces(value: number) {
  const [digits, exponent] = String(value).split("e");
  return Math.max(0, (digits?.split(".")[1]?.length ?? 0) - Number(exponent ?? 0));
}

/** A controlled numeric track. Changing the preview during a drag is local to the host. */
export function Slider(props: SliderProps) {
  const [local, setLocal] = createSignal(50);
  const colors = () => resolveTheme(props.theme);
  const range = createMemo(() => {
    const min = numeric(props.min ?? 0);
    const max = numeric(props.max ?? 100);
    const step = props.step ?? 5;
    const value = props.value === undefined ? Math.max(min, Math.min(max, local())) : numeric(props.value);
    const valid = [min, max, step, value, max - min].every(Number.isFinite)
      && min < max && min <= value && value <= max && step > 0 && min + step > min && max - step < max;
    const digits = Math.max(decimalPlaces(min), decimalPlaces(step));
    let scale = digits <= 15 ? 10 ** digits : 0;
    // Match Rune's bounded integer grid. A common binary unit preserves
    // small ticks near zero without subtracting two very large positions.
    const extent = Math.max(Math.abs(min), Math.abs(max), step);
    if (valid && ((scale === 1 && extent >= 1e36) || (!scale && (max - min) / step >= 2 ** 52))) {
      const unit = 2 ** (Math.floor(Math.log2(extent)) - 116);
      if (Number.isFinite(1 / unit) && min % unit === 0 && step % unit === 0) scale = 1 / unit;
    }
    return { min, max, step, valid, digits, scale, value };
  });
  const disabled = () => !!props.disabled || (props.value !== undefined && !props.onValueChange);
  const current = liveChoice(() => range().valid && !disabled());
  function commit(next: unknown) {
    const { min, max, valid, value } = range();
    if (!valid || disabled() || typeof next !== "number" || !Number.isFinite(next)
        || next < min || next > max || next === value) return;
    if (props.value === undefined) setLocal(next);
    props.onValueChange?.(next);
  }
  function adjust(direction: 1 | -1) {
    const { min, max, step, digits, scale, value, valid } = range();
    const binary = scale <= 1 || digits > 15;
    if (!valid) return;
    function clean(point: number) {
      return scale && Math.abs(point * scale) <= Number.MAX_SAFE_INTEGER
        ? Math.round(point * scale) / scale : point;
    }
    function ahead(point: number) {
      return direction > 0 ? point > value : point < value;
    }
    function units(n: number) {
      // Bound the scaled units like the renderer. Integer inputs are
      // exact even when printed in exponent notation.
      const scaled = Math.round(n * scale);
      if (!scale || Math.abs(scaled) >= 1e36) return;
      if (binary || Number.isSafeInteger(scaled)) return scaled / scale === n ? BigInt(scaled) : undefined;
      if (Number.isInteger(n)) return BigInt(n) * BigInt(scale);
      // Scaling can erase the last digits of the shortest decimal spelling.
      const [whole, fraction = ""] = String(n).split(".");
      if (fraction.length <= digits) return BigInt(whole + fraction.padEnd(digits, "0"));
    }
    function tick(units: bigint) {
      const scaled = Number(units);
      // Outside the safe range, round once after applying the exponent.
      return binary || Number.isSafeInteger(scaled) ? scaled / scale : Number(`${units}e-${digits}`);
    }
    const origin = units(min);
    const spacing = units(step);
    const start = Math.round(value * scale);
    let anchor = Number.isSafeInteger(start) ? BigInt(start) : units(value);
    if (origin !== undefined && spacing !== undefined && anchor !== undefined) {
      const point = tick(anchor);
      if (ahead(point)) {
        // Only accept the raw value of this exact tick (such as 0.1 + 0.2).
        // For adjacent floats the midpoint rounds back to one of them.
        const middle = (point + value) / 2;
        const distance = anchor - origin;
        const index = Number(distance / spacing);
        const sameTick = !binary && (middle === point || middle === value)
          && distance % spacing === BigInt(0) && Number.isSafeInteger(index)
          && min + index * step === value;
        if (!sameTick) anchor -= BigInt(direction);
      }
      const remainder = (anchor - origin) % spacing;
      const delta = direction > 0 ? spacing - remainder : -(remainder || spacing);
      let next = tick(anchor + delta);
      // Two adjacent decimal ticks can round to the same number.
      if (next === value) next = tick(anchor + delta + BigInt(direction) * spacing);
      commit(Math.min(max, Math.max(min, next)));
      return;
    }
    // Subtracting a very large step from the first tick can erase the origin.
    if (direction < 0 && value <= min + step) {
      commit(min);
      return;
    }
    const phase = (value % step - min % step) % step;
    const offset = Math.round(phase / step) * step - phase;
    const raw = value + offset;
    // Match Rune for repeating fractions and overflowing nearest ticks.
    // Only trust the index if adjacent ticks bracket the current value.
    if (!scale || !Number.isFinite(raw)) {
      const index = Math.round((value - min) / step);
      // At 2^52 an index loses half steps. Use the local phase as Rune does.
      if (index < 2 ** 52) {
        const point = (i: number) => min + Math.max(0, i) * step;
        const first = ahead(point(index)) ? index : index + direction;
        if (ahead(point(first)) && !ahead(point(first - direction))) {
          commit(Math.min(max, point(first)));
          return;
        }
      }
    }
    // A distant origin can lose even a whole tick in (value - min) / step.
    // Keep local remainders for wide integers and ambiguous intervals.
    const point = clean(raw);
    // Fold an inward step into the offset before adding an overflowing tick.
    const adjacent = Number.isFinite(raw) ? raw + direction * step : value + (offset + direction * step);
    const next = ahead(raw) && ahead(point) ? point : clean(adjacent);
    commit(Math.min(max, Math.max(min, next)));
  }
  return (
    <Show when={range().valid} fallback={
      <label id={props.id} role="alert" invalid={true} color={colors().errorText}>Invalid slider range</label>
    }>
      <row gap={8} align="center" flexWrap={true}>
        <Button id={props.id ? `${props.id}-dec` : undefined} variant="secondary" size="sm" theme={props.theme}
          name={props.name ? `Decrease ${props.name}` : "Decrease"} label="−"
          disabled={disabled() || range().value <= range().min} onClick={() => adjust(-1)} />
        <row id={props.id} role="slider" name={props.name} description={props.description} theme={props.theme}
          color={colors().primary} value={range().value} min={range().min} max={range().max} step={range().step}
          width={120} height={32} align="center" disabled={disabled()}
          focusable={props.focusable} autoFocus={props.autoFocus} tabIndex={props.tabIndex}
          onFocus={props.onFocus} onBlur={props.onBlur}
          onChange={(ev: { value?: unknown }) => { if (current(ev)) commit(ev.value); }} />
        <label>{String(range().value)}</label>
        <Button id={props.id ? `${props.id}-inc` : undefined} variant="secondary" size="sm" theme={props.theme}
          name={props.name ? `Increase ${props.name}` : "Increase"} label="+"
          disabled={disabled() || range().value >= range().max} onClick={() => adjust(1)} />
      </row>
    </Show>
  );
}

/** UI Kit primitive for the `Toggle` component. */
export function Toggle(props: ToggleProps) {
  const [local, setLocal] = createSignal(false);
  const content = createMemo(() => props.children ?? props.label);
  const name = () => {
    const explicit = controlName(props.name);
    if (explicit || props.label != null) return explicit;
    const value = content();
    return typeof value === "string" || typeof value === "number" ? controlName(String(value)) : undefined;
  };
  const pressed = () => props.pressed ?? local();
  const current = liveChoice(pressed);
  const disabled = () => props.disabled || (props.pressed !== undefined && !props.onPressedChange);
  return (
    <Button {...props}
      name={name()}
      disabled={disabled()}
      selected={pressed()} variant={pressed() ? "default" : "secondary"}
      onClick={() => {
        const value = current();
        if (value === undefined || disabled()) return;
        const next = !value;
        if (props.pressed === undefined) setLocal(next);
        props.onPressedChange?.(next);
      }}
    >
      {content()}
    </Button>
  );
}

/** UI Kit primitive for the `ToggleGroup` component. */
export function ToggleGroup(props: ToggleGroupProps) {
  return (
    <row id={props.id} name={props.name} role="radiogroup" gap={4} flexWrap={true}>
      <Choices {...props} options={props.items} />
    </row>
  );
}

/** UI Kit primitive for the `NativeSelect` component. */
export function NativeSelect(props: RadioGroupProps) {
  return (
    <row id={props.id} name={props.name} role="radiogroup" gap={4} flexWrap={true}>
      <Choices {...props} />
    </row>
  );
}

/** UI Kit primitive for the `InputOTP` component. */
export function InputOTP(props: InputOTPProps) {
  const limit = () => Math.max(0, Math.trunc(props.maxLength ?? 6));
  const placeholder = createMemo(() => {
    if (props.placeholder) return props.placeholder;
    // Bound only the generated hint, never the caller's code length.
    const length = limit();
    return length <= 64 ? "0".repeat(length) : "";
  });
  return (
    <Input
      id={props.id}
      name={controlName(props.name) ?? controlName(props.placeholder) ?? "One-time code"}
      description={props.description}
      theme={props.theme}
      disabled={props.disabled}
      autoFocus={props.autoFocus}
      focusable={props.focusable}
      tabIndex={props.tabIndex}
      onFocus={props.onFocus}
      onBlur={props.onBlur}
      value={props.value}
      placeholder={placeholder()}
      onInput={(v: string) => props.onChange?.(Array.from(v).slice(0, limit()).join(""))}
    />
  );
}

/** UI Kit primitive for the `Questionnaire` component. */
export function Questionnaire(props: BaseProps & { title?: unknown }) {
  return (
    <column id={props.id} role="form" gap={8}>
      <Show when={hasContent(props.title)}>
        <label fontWeight="bold">{props.title}</label>
      </Show>
      {props.children}
    </column>
  );
}
