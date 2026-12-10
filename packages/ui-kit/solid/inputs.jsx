import { createMemo, For, Show } from "solid-js";
import { themes, scales } from "../tokens.js";

export function Label(props) {
  return <label id={props.id} fontSize={scales.fontSize.sm} fontWeight="medium">{props.children ?? props.text}</label>;
}

export function Field(props) {
  return (
    <column id={props.id} gap={4}>
      <Show when={props.label}>
        <Label>{props.label}</Label>
      </Show>
      {props.children}
      <Show when={props.description}>
        <label fontSize={11} color={themes.dark.mutedForeground}>{props.description}</label>
      </Show>
      <Show when={props.error}>
        <label fontSize={11} color={themes.dark.destructive}>{props.error}</label>
      </Show>
    </column>
  );
}

export function Input(props) {
  return (
    <input
      id={props.id}
      testId={props.testId}
      role="textbox"
      name={props.name || props.placeholder}
      value={props.value ?? ""}
      placeholder={props.placeholder ?? ""}
      disabled={!!props.disabled}
      readOnly={!!props.readOnly}
      invalid={!!props.invalid}
      onInput={(ev) => props.onInput?.(ev.value ?? ev.text ?? "")}
      onChange={(ev) => props.onChange?.(ev.value ?? ev.text ?? "")}
    />
  );
}

export function Textarea(props) {
  return (
    <textarea
      id={props.id}
      testId={props.testId}
      role="textbox"
      value={props.value ?? ""}
      placeholder={props.placeholder ?? ""}
      disabled={!!props.disabled}
      height={props.height || 80}
      onInput={(ev) => props.onInput?.(ev.value ?? ev.text ?? "")}
    />
  );
}

export function InputGroup(props) {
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

export function Checkbox(props) {
  return (
    <checkbox
      id={props.id}
      testId={props.testId}
      role="checkbox"
      label={props.label}
      checked={!!props.checked}
      disabled={!!props.disabled}
      onChange={(ev) => props.onCheckedChange?.(ev.checked ?? !props.checked)}
      onClick={() => props.onCheckedChange?.(!props.checked)}
    />
  );
}

export function Switch(props) {
  return (
    <switch
      id={props.id}
      testId={props.testId}
      role="switch"
      label={props.label}
      checked={!!props.checked}
      disabled={!!props.disabled}
      onChange={(ev) => props.onCheckedChange?.(ev.checked ?? !props.checked)}
      onClick={() => props.onCheckedChange?.(!props.checked)}
    />
  );
}

export function RadioGroup(props) {
  const options = () => props.options || [];
  return (
    <column id={props.id} role="radiogroup" gap={4}>
      <For each={options()}>
        {(opt) => (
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

export function Slider(props) {
  const min = () => Number(props.min ?? 0);
  const max = () => Number(props.max ?? 100);
  const val = createMemo(() => Math.max(min(), Math.min(max(), Number(props.value ?? 50))));
  const pct = createMemo(() => Math.max(0, Math.min(100, ((val() - min()) / Math.max(1, max() - min())) * 100)));
  const step = props.step ?? 5;
  const t = createMemo(() => themes[props.theme || "dark"] || themes.dark);
  return (
    <row id={props.id} role="slider" value={val()} gap={8} align="center">
      <button id={props.id ? `${props.id}-dec` : undefined} onClick={() => props.onValueChange?.(Math.max(min(), val() - step))}>-</button>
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
      <button id={props.id ? `${props.id}-inc` : undefined} onClick={() => props.onValueChange?.(Math.min(max(), val() + step))}>+</button>
    </row>
  );
}

export function Toggle(props) {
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

export function ToggleGroup(props) {
  const items = () => props.items || [];
  return (
    <row id={props.id} role="group" gap={4}>
      <For each={items()}>
        {(it) => (
          <Toggle pressed={props.value === it.value} onPressedChange={() => props.onValueChange?.(it.value)}>
            {it.label}
          </Toggle>
        )}
      </For>
    </row>
  );
}

export function NativeSelect(props) {
  const options = () => props.options || [];
  return (
    <row id={props.id} role="combobox" gap={4}>
      <For each={options()}>
        {(opt) => (
          <button selected={props.value === opt.value} onClick={() => props.onValueChange?.(opt.value)}>
            {opt.label}
          </button>
        )}
      </For>
    </row>
  );
}

export function InputOTP(props) {
  return (
    <Input
      id={props.id}
      value={props.value}
      placeholder={props.placeholder || "000000"}
      onInput={(v) => props.onChange?.(String(v).slice(0, props.maxLength || 6))}
    />
  );
}

export function Questionnaire(props) {
  return (
    <column id={props.id} role="form" gap={8}>
      <Show when={props.title}>
        <label fontWeight="bold">{props.title}</label>
      </Show>
      {props.children}
    </column>
  );
}
