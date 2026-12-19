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
