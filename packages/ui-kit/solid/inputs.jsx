import { themes, scales } from "../tokens.js";

export function Label(props) {
  return <label id={props.id} fontSize={scales.fontSize.sm} fontWeight="medium">{props.children ?? props.text}</label>;
}

export function Field(props) {
  return (
    <column id={props.id} gap={4}>
      {props.label && <Label>{props.label}</Label>}
      {props.children}
      {props.description && <label fontSize={11} color={themes.dark.mutedForeground}>{props.description}</label>}
      {props.error && <label fontSize={11} color={themes.dark.destructive}>{props.error}</label>}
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
      {props.prefix && <label>{props.prefix}</label>}
      {props.children}
      {props.suffix && <label>{props.suffix}</label>}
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
      {options().map((opt) => (
        <button
          id={props.id ? `${props.id}-${opt.value}` : undefined}
          role="radio"
          selected={props.value === opt.value}
          onClick={() => props.onValueChange?.(opt.value)}
        >
          {(props.value === opt.value ? "(o) " : "( ) ") + opt.label}
        </button>
      ))}
    </column>
  );
}

export function Slider(props) {
  const val = () => Number(props.value ?? 50);
  const step = props.step ?? 5;
  return (
    <row id={props.id} role="slider" value={val()} gap={6}>
      <button onClick={() => props.onValueChange?.(Math.max(props.min ?? 0, val() - step))}>-</button>
      <label>{`${val()}`}</label>
      <button onClick={() => props.onValueChange?.(Math.min(props.max ?? 100, val() + step))}>+</button>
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
      {items().map((it) => (
        <Toggle pressed={props.value === it.value} onPressedChange={() => props.onValueChange?.(it.value)}>
          {it.label}
        </Toggle>
      ))}
    </row>
  );
}

export function NativeSelect(props) {
  const options = () => props.options || [];
  return (
    <row id={props.id} role="combobox" gap={4}>
      {options().map((opt) => (
        <button selected={props.value === opt.value} onClick={() => props.onValueChange?.(opt.value)}>
          {opt.label}
        </button>
      ))}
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
      {props.title && <label fontWeight="bold">{props.title}</label>}
      {props.children}
    </column>
  );
}
