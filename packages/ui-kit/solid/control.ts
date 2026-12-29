import { flush, onCleanup } from "solid-js";

// A previous event in this host batch may have changed or unmounted the control.
export function liveChoice<T>(read: () => T) {
  let mounted = true;
  onCleanup(() => { mounted = false; });
  return () => {
    flush();
    return mounted ? read() : undefined;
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
