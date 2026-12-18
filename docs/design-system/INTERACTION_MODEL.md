# Cavetto Interaction Model & Minimal Focus Contract (P2)

- **Status:** Accepted P2 baseline (minimal focus & keyboard model active; full 4-way D-pad & TV remote traversal reserved for future post-P9 TV unfreezing)
- **Design authority:** [Design Philosophy §6](./PHILOSOPHY.md#6-unified-identity-adaptive-presentation)
- **Host implementation boundary:** [`crates/cavetto-scene-mutation/src/contract.rs`](../../crates/cavetto-scene-mutation/src/contract.rs) and [`crates/cavetto-gpui-host-renderer/src/`](../../crates/cavetto-gpui-host-renderer/src/renderer.rs)

## 1. Core Focus & Keyboard Semantics

All interactive Cavetto controls (`Button`, `Input`, `Textarea`, `Checkbox`, `Switch`, and any node declaring `focusable: true`) participate in one unified Host focus model backed by persistent `NodeHostEntry::focus_handle`:

1. **Focusable declaration:**
   - Interactive controls default to `focusable: true` unless `disabled: true` or `focusable: false`.
   - Non-interactive containers default to `focusable: false` unless explicitly marked `focusable: true`.
   - `tabIndex` (optional integer): negative (`-1`) excludes from `Tab` sequence while permitting programmatic focus; `0` or positive orders traversal within the active `FocusScope`.
2. **Focus scopes (`FocusScope`):**
   - Root viewport establishes the base focus scope.
   - Modal `OverlayScope` (`modal: true`, `open: true`) establishes a trapped focus scope:
     - On open, Host captures the previously focused node ID (`restore_focus_node`) and moves focus into the overlay (first focusable descendant or overlay container).
     - `Tab` / `Shift+Tab` wraps strictly within the active modal `FocusScope`.
     - Pressing `Escape` dispatches `"dismiss"` when `dismiss_on_escape` is enabled.
     - On close/removal, Host restores focus to `restore_focus_node` if that node still exists and is focusable.
3. **Keyboard activation:**
   - `Enter` / `Space` on focused `Button`, `Checkbox`, or `Switch` activates `"click"` / `"change"` through the normal Host event chain.

## 2. Reserved Extensible Attributes (Directional / TV Pre-Allocation)

Per the post-P9 TV freeze boundary ([TV Platform Support Plan](../rfcs/TV_PLATFORM_SUPPORT_PLAN.md)), [`contract.rs`](../../crates/cavetto-scene-mutation/src/contract.rs) parses and validates the following attributes now without activating D-pad geometric traversal yet:

- `focusable`: `bool`
- `tabIndex` / `tab_index`: `i32`
- `focusScope` / `focus_scope`: `bool`
- Reserved directional hint slots (parsed into `FocusProps`, no-op until TV unfreezes): `focusUp`, `focusDown`, `focusLeft`, `focusRight` (public ID strings).

## 3. Platform & Accessibility Boundary

- Respect OS-owned text entry / IME (`InputHostState` anti-bounce epoch guard).
- Visual focus rings (`ring` token `#829D89` dark / `#4E6B56` light) are rendered directly by the Host Renderer from `focus_handle.is_focused(window)` so focus state matches actual [GPUI](../specs/gpui-backend.md) focus.
- Visual focus remains distinct from platform screen-reader accessibility focus until full native AT-SPI / VoiceOver / TalkBack integration is completed.
