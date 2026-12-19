import { createMemo, For, Show } from "solid-js";
import { resolveTheme, themes, scales } from "../tokens.js";
import type { ControlProps } from "./control";

interface BaseProps { id?: string | undefined; children?: unknown; }
interface LabelProps extends BaseProps { text?: unknown; }
interface FieldProps extends BaseProps { theme?: string; label?: unknown; description?: unknown; error?: unknown; }
interface TextInputProps extends BaseProps, ControlProps {
  testId?: string | undefined; value?: string | undefined;
  placeholder?: string | undefined; required?: boolean | undefined; readOnly?: boolean | undefined;
  invalid?: boolean | undefined; height?: number | undefined;
  onInput?: ((value: string) => void) | undefined; onChange?: ((value: string) => void) | undefined;
}
interface InputGroupProps extends BaseProps { prefix?: unknown; suffix?: unknown; }
interface CheckProps extends BaseProps, ControlProps {
  testId?: string | undefined; label?: unknown; checked?: boolean | undefined;
  onCheckedChange?: ((checked: boolean) => void) | undefined;
}
interface RadioOption { value: string; label: string; }
interface RadioGroupProps { id?: string | undefined; options?: RadioOption[] | undefined; value?: string | undefined; onValueChange?: ((value: string) => void) | undefined; }
interface SliderProps {
  id?: string | undefined; min?: number | string | undefined; max?: number | string | undefined;
  value?: number | string | undefined; step?: number | undefined; theme?: string | undefined;
  onValueChange?: ((value: number) => void) | undefined;
}
interface ToggleProps extends BaseProps { label?: unknown; pressed?: boolean | undefined; onPressedChange?: ((pressed: boolean) => void) | undefined; }
interface ToggleItem { value: string; label: string; }
interface ToggleGroupProps { id?: string | undefined; items?: ToggleItem[] | undefined; value?: string | undefined; onValueChange?: ((value: string) => void) | undefined; }
interface NativeSelectProps { id?: string | undefined; options?: RadioOption[] | undefined; value?: string | undefined; onValueChange?: ((value: string) => void) | undefined; }
interface InputOTPProps { id?: string | undefined; value?: string | undefined; placeholder?: string | undefined; maxLength?: number | undefined; onChange?: ((value: string) => void) | undefined; }

/** UI Kit primitive for the `Label` component. */
export function Label(props: LabelProps) {
  return <label id={props.id} fontSize={scales.fontSize.sm} fontWeight="medium">{props.children ?? props.text}</label>;
}

/** UI Kit primitive for the `Field` component. */
export function Field(props: FieldProps) {
  const colors = () => resolveTheme(props.theme);
  return (
    <column id={props.id} gap={4} color={props.theme ? colors().foreground : undefined}>
      <Show when={props.label}>
        <Label>{props.label}</Label>
      </Show>
      {props.children}
      <Show when={props.description}>
        <label fontSize={11} color={colors().mutedForeground}>{props.description}</label>
      </Show>
      <Show when={props.error}>
        <label fontSize={11} color={colors().errorText}>{props.error}</label>
      </Show>
    </column>
  );
}

/** UI Kit primitive for the `Input` component. */
export function Input(props: TextInputProps) {
  return (
    <input
      id={props.id}
      testId={props.testId}
      role="textbox"
      theme={props.theme}
      color={props.theme ? resolveTheme(props.theme).foreground : undefined}
      background={props.theme ? resolveTheme(props.theme).input : undefined}
      name={props.name || props.placeholder}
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
      onInput={(ev: { value?: string; text?: string }) => !props.disabled && !props.readOnly && props.onInput?.(ev.value ?? ev.text ?? "")}
      onChange={(ev: { value?: string; text?: string }) => !props.disabled && !props.readOnly && props.onChange?.(ev.value ?? ev.text ?? "")}
    />
  );
}

/** UI Kit primitive for the `Textarea` component. */
export function Textarea(props: TextInputProps) {
  return (
    <textarea
      id={props.id}
      testId={props.testId}
      role="textbox"
      theme={props.theme}
      color={props.theme ? resolveTheme(props.theme).foreground : undefined}
      background={props.theme ? resolveTheme(props.theme).input : undefined}
      name={props.name || props.placeholder}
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
      onInput={(ev: { value?: string; text?: string }) => !props.disabled && !props.readOnly && props.onInput?.(ev.value ?? ev.text ?? "")}
      onChange={(ev: { value?: string; text?: string }) => !props.disabled && !props.readOnly && props.onChange?.(ev.value ?? ev.text ?? "")}
    />
  );
}

/** UI Kit primitive for the `InputGroup` component. */
export function InputGroup(props: InputGroupProps) {
  return (
    <row id={props.id} gap={4} borderColor={themes.dark.border} borderWidth={1} radius={6} padding={4}>
      <Show when={props.prefix}>
        <label>{props.prefix}</label>
      </Show>
      {props.children}
      <Show when={props.suffix}>
        <label>{props.suffix}</label>
      </Show>
    </row>
  );
}

/** UI Kit primitive for the `Checkbox` component. */
export function Checkbox(props: CheckProps) {
  return (
    <checkbox
      id={props.id}
      testId={props.testId}
      role="checkbox"
      label={props.label}
      minHeight={32}
      theme={props.theme}
      color={props.theme ? resolveTheme(props.theme).foreground : undefined}
      name={props.name}
      description={props.description}
      autoFocus={props.autoFocus}
      focusable={props.focusable}
      tabIndex={props.tabIndex}
      onFocus={props.onFocus}
      onBlur={props.onBlur}
      checked={!!props.checked}
      disabled={!!props.disabled}
      onChange={(ev: { checked?: boolean }) => !props.disabled && props.onCheckedChange?.(ev.checked ?? !props.checked)}
      onClick={() => !props.disabled && props.onCheckedChange?.(!props.checked)}
    />
  );
}

/** UI Kit primitive for the `Switch` component. */
export function Switch(props: CheckProps) {
  return (
    <switch
      id={props.id}
      testId={props.testId}
      role="switch"
      label={props.label}
      minHeight={32}
      theme={props.theme}
      color={props.theme ? resolveTheme(props.theme).foreground : undefined}
      name={props.name}
      description={props.description}
      autoFocus={props.autoFocus}
      focusable={props.focusable}
      tabIndex={props.tabIndex}
      onFocus={props.onFocus}
      onBlur={props.onBlur}
      checked={!!props.checked}
      disabled={!!props.disabled}
      onChange={(ev: { checked?: boolean }) => !props.disabled && props.onCheckedChange?.(ev.checked ?? !props.checked)}
      onClick={() => !props.disabled && props.onCheckedChange?.(!props.checked)}
    />
  );
}

/** UI Kit primitive for the `RadioGroup` component. */
export function RadioGroup(props: RadioGroupProps) {
  const options = () => props.options || [];
  return (
    <column id={props.id} role="radiogroup" gap={4}>
      <For each={options()}>
        {(opt: RadioOption) => (
          <button
            id={props.id ? `${props.id}-${opt.value}` : undefined}
            role="radio"
            selected={props.value === opt.value}
            onClick={() => props.onValueChange?.(opt.value)}
          >
            {(props.value === opt.value ? "(o) " : "( ) ") + opt.label}
          </button>
        )}
      </For>
    </column>
  );
}

/** UI Kit primitive for the `Slider` component. */
export function Slider(props: SliderProps) {
  const min = () => Number(props.min ?? 0);
  const max = () => Number(props.max ?? 100);
  const val = createMemo(() => Math.max(min(), Math.min(max(), Number(props.value ?? 50))));
  const pct = createMemo(() => Math.max(0, Math.min(100, ((val() - min()) / Math.max(1, max() - min())) * 100)));
  const step = () => props.step ?? 5;
  const t = createMemo(() => resolveTheme(props.theme));
  return (
    <row id={props.id} role="slider" value={val()} gap={8} align="center">
      <button id={props.id ? `${props.id}-dec` : undefined} onClick={() => props.onValueChange?.(Math.max(min(), val() - step()))}>-</button>
      <row width={120} height={14} align="center" position="relative">
        <panel width={120} height={6} radius={9999} background={t().secondary} overflow="hidden">
          <panel width={Math.max(4, Math.round(pct() * 1.2))} height={6} radius={9999} background={t().primary} />
        </panel>
        <panel
          position="absolute"
          left={Math.max(0, Math.min(108, Math.round(pct() * 1.08)))}
          top={1}
          width={12}
          height={12}
          radius={9999}
          background={t().foreground}
          borderColor={t().primary}
          borderWidth={2}
        />
      </row>
      <label>{`${val()}`}</label>
      <button id={props.id ? `${props.id}-inc` : undefined} onClick={() => props.onValueChange?.(Math.min(max(), val() + step()))}>+</button>
    </row>
  );
}

/** UI Kit primitive for the `Toggle` component. */
export function Toggle(props: ToggleProps) {
  return (
    <button
      id={props.id}
      role="button"
      selected={!!props.pressed}
      variant={props.pressed ? "default" : "outline"}
      onClick={() => props.onPressedChange?.(!props.pressed)}
    >
      {props.children ?? props.label}
    </button>
  );
}

/** UI Kit primitive for the `ToggleGroup` component. */
export function ToggleGroup(props: ToggleGroupProps) {
  const items = () => props.items || [];
  return (
    <row id={props.id} role="group" gap={4}>
      <For each={items()}>
        {(it: ToggleItem) => (
          <Toggle pressed={props.value === it.value} onPressedChange={() => props.onValueChange?.(it.value)}>
            {it.label}
          </Toggle>
        )}
      </For>
    </row>
  );
}

/** UI Kit primitive for the `NativeSelect` component. */
export function NativeSelect(props: NativeSelectProps) {
  const options = () => props.options || [];
  return (
    <row id={props.id} role="combobox" gap={4}>
      <For each={options()}>
        {(opt: RadioOption) => (
          <button selected={props.value === opt.value} onClick={() => props.onValueChange?.(opt.value)}>
            {opt.label}
          </button>
        )}
      </For>
    </row>
  );
}

/** UI Kit primitive for the `InputOTP` component. */
export function InputOTP(props: InputOTPProps) {
  return (
    <Input
      id={props.id}
      value={props.value}
      placeholder={props.placeholder || "000000"}
      onInput={(v: string) => props.onChange?.(String(v).slice(0, props.maxLength || 6))}
    />
  );
}

/** UI Kit primitive for the `Questionnaire` component. */
export function Questionnaire(props: BaseProps & { title?: unknown }) {
  return (
    <column id={props.id} role="form" gap={8}>
      <Show when={props.title}>
        <label fontWeight="bold">{props.title}</label>
      </Show>
      {props.children}
    </column>
  );
}
