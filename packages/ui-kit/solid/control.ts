import { flush, onCleanup } from "solid-js";
import { isCurrentEvent } from "../../../shared/scene.js";

// Optional display slots accept numeric content, including zero.
export function hasContent(value: unknown) {
  return value === 0 || Boolean(value);
}

/** Omit blank names without trimming meaningful text. */
export function controlName(value: string | undefined) {
  return value?.trim() ? value : undefined;
}

/** Name a landmark from plain visible content without stringifying JSX. */
export function contentName(value: unknown) {
  if (typeof value === "number" && Number.isFinite(value)) return String(value);
  return typeof value === "string" ? controlName(value) : undefined;
}

/** Preserve the visible label and give an unnamed choice a usable alternative. */
export function choiceName(label: string, value: string, index: number, count: number) {
  return label.trim() ? label : value.trim() || `Option ${index + 1} of ${count}`;
}

// A previous event in this host batch may have changed or unmounted the control.
export function liveChoice<T>(read: () => T) {
  let mounted = true;
  onCleanup(() => { mounted = false; });
  return (event?: unknown) => {
    flush();
    // A keyed item can remain mounted while its ID or an ancestor changes.
    return mounted && (event === undefined || isCurrentEvent(event)) ? read() : undefined;
  };
}

/** Shared focus and accessible metadata for controls that can receive input. */
export interface ControlProps {
  name?: string | undefined;
  theme?: string | undefined;
  description?: string | undefined;
  disabled?: boolean | undefined;
  /** Prefer this enabled control when its containing dialog opens. */
  autoFocus?: boolean | undefined;
  focusable?: boolean | undefined;
  tabIndex?: number | undefined;
  onFocus?: (() => void) | undefined;
  onBlur?: (() => void) | undefined;
}
