# Cavetto Visual Language (P1)

- **Status:** Accepted P1 specification (implements [Design Philosophy](./PHILOSOPHY.md) & [Brand Color System](../brand/color-system.md))
- **Scope:** Geometry, color semantics, surfaces, borders, typography, spacing, and flat elevation rules for Cavetto-owned interfaces and the Cavetto [UI Kit](../ui-kit/README.md)
- **Token authority:** [Semantic Tokens (TOKENS.md)](./TOKENS.md)

## 1. Visual Direction: Architectural Geometric

Cavetto uses an **Architectural Geometric + Flat** visual language:

1. **Structural boundaries over depth effects:** Separate surfaces with crisp `1px` borders, tonal contrast, and measured whitespace rather than blurred glass, heavy drop shadows, or gradients-as-decoration.
2. **Restrained radii:** Sharp geometric corners (`2px`–`6px`) preserve structural clarity; reserve pill/full radii strictly for circular avatars/status dots or compact tags.
3. **Calm surface hierarchy:** Content sits on clear, matte surfaces derived from the Cavetto brand palette (`Graphite`, `Warm White`, `Soft Grey`, `Sage Green`, `Warm Gold`, `Grey Blue`).
4. **Honest interactive feedback:** Hover, pressed, focused, disabled, and invalid states are communicated through surface shifts, crisp focus rings, and explicit contrast changes—never relying on motion or color alone.

## 2. Brand-Grounded Color Architecture

Cavetto replaces all earlier placeholder Tailwind/Slate defaults (`#0f172a`, `#1e293b`, `#2563eb`, `#38bdf8`) via Clean Break with Cavetto-owned brand-grounded semantic roles:

| Brand anchor | Hex | Interface role |
|---|---|---|
| Graphite | `#272926` | Primary dark surface anchor & high-contrast light-mode ink |
| Warm White | `#F4F1EA` | Primary light background & dark-mode primary ink |
| Soft Grey | `#B9BBB3` | Neutral borders, dividers, and muted secondary ink (dark mode) |
| Sage Green | `#829D89` | Primary brand action & focus ring anchor (with high-contrast text pairing) |
| Warm Gold | `#D6A477` | Warning / attention accent |
| Grey Blue | `#869BB8` | Informational / secondary accent |

> **Contrast rule ([Brand Color System §3](../brand/color-system.md)):** Sage Green (`#829D89`), Warm Gold (`#D6A477`), Grey Blue (`#869BB8`), and Soft Grey (`#B9BBB3`) are visual palette colors—not automatic small-text ink on Warm White. Semantic foreground/background pairs in [`TOKENS.md`](./TOKENS.md) enforce accessible contrast on both dark and light themes.

## 3. Geometry, Spacing, and Elevation

- **Spacing grid:** Base `4px` architectural unit (`0, 4, 8, 12, 16, 24, 32`).
- **Corner radii:** `none: 0`, `sm: 2`, `md: 4`, `lg: 6`, `full: 9999`.
- **Borders:** `1px` crisp structural hairlines for cards, inputs, tables, and overlays.
- **Elevation:**
  - Resting surfaces (`background`, `card`, `muted`): flat (`0` shadow, `1px` border).
  - Floating overlays (`popover`, `menu`, `modal`): subtle bounded `BoxShadow` strictly to separate stacked layers over content.
  - Heavy GPU depth effects are outside the default visual style; this does not constrain general engine capabilities or third-party presentation. Engine work is owned by [DOM-SCN](../product/domains/scene-rendering.md).

## 4. Typography

- **Primary UI font:** `IBM Plex Sans` (bundled in Host) / platform sans fallback.
- **Monospace / numeric / diagnostic font:** System monospace for `Trace`, `Kbd`, IDs, and tabular metrics.
- **Scale:** `xs: 11px`, `sm: 13px`, `base: 14px`, `lg: 16px`, `xl: 20px`.
