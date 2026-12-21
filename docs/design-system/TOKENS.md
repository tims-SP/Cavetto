# Cavetto Design Tokens (P1)

- **Status:** Accepted P1 specification. [UI Kit](../ui-kit/README.md) tokens are defined in [`tokens.ts`](../../packages/ui-kit/tokens.ts) and re-exported through [`tokens.js`](../../packages/ui-kit/tokens.js).
- **Visual authority:** [Visual Language (VISUAL_LANGUAGE.md)](./VISUAL_LANGUAGE.md)

## 1. Semantic Theme Tokens

### Dark Theme — Architectural Graphite

| Token | Value | Role |
|---|---|---|
| `background` | `#1B1C1A` | Root viewport canvas (deep Graphite) |
| `foreground` | `#F4F1EA` | Primary text (Warm White) |
| `card` | `#272926` | Card & resting panel surface (Brand Graphite) |
| `cardForeground` | `#F4F1EA` | Text on card |
| `popover` | `#2F312E` | Floating overlay/popover/dialog surface |
| `popoverForeground` | `#F4F1EA` | Text on overlay |
| `primary` | `#829D89` | Primary interactive fill (Brand Sage Green) |
| `primaryHover` | `#718D78` | Primary hover fill |
| `primaryForeground` | `#1B1C1A` | High-contrast ink on Sage Green |
| `secondary` | `#353733` | Secondary button / surface |
| `secondaryHover` | `#41443F` | Secondary hover fill |
| `secondaryForeground` | `#F4F1EA` | Text on secondary |
| `muted` | `#242623` | Subtle container / alternating row |
| `mutedForeground` | `#B9BBB3` | Secondary/placeholder text (Brand Soft Grey) |
| `accent` | `#869BB8` | Informational highlight / active indicator (Brand Grey Blue) |
| `accentForeground` | `#1B1C1A` | High-contrast ink on Grey Blue |
| `warning` | `#D6A477` | Warning / attention badge & border (Brand Warm Gold) |
| `warningForeground` | `#1B1C1A` | High-contrast ink on Warm Gold |
| `errorText` | `#F3918A` | Validation error text on a dark surface |
| `destructive` | `#B5443E` | Destructive action fill |
| `destructiveHover` | `#9E3934` | Destructive hover fill |
| `destructiveForeground` | `#F4F1EA` | Text on destructive |
| `border` | `#444741` | Default `1px` structural hairline |
| `input` | `#1F201D` | Input control background |
| `ring` | `#829D89` | Keyboard / pointer focus ring |
| `backdrop` | `#121311CC` | Modal backdrop scrim |

### Light Theme — Architectural Warm White

| Token | Value | Role |
|---|---|---|
| `background` | `#F4F1EA` | Root viewport canvas (Brand Warm White) |
| `foreground` | `#272926` | Primary text (Brand Graphite) |
| `card` | `#FAF8F3` | Card & resting panel surface |
| `cardForeground` | `#272926` | Text on card |
| `popover` | `#FFFFFF` | Floating overlay/popover/dialog surface |
| `popoverForeground` | `#272926` | Text on overlay |
| `primary` | `#4E6B56` | Accessible deep Sage fill for crisp contrast with `#F4F1EA` |
| `primaryHover` | `#415B48` | Primary hover fill |
| `primaryForeground` | `#F4F1EA` | Warm White ink on primary |
| `secondary` | `#E6E2D8` | Secondary button / surface |
| `secondaryHover` | `#DCD7CA` | Secondary hover fill |
| `secondaryForeground` | `#272926` | Graphite text on secondary |
| `muted` | `#ECE9E1` | Subtle container / alternating row |
| `mutedForeground` | `#585A55` | Accessible muted Graphite text |
| `accent` | `#546D8E` | Accessible Grey Blue accent |
| `accentForeground` | `#F4F1EA` | Warm White ink on accent |
| `warning` | `#B87D4B` | Accessible Warm Gold warning fill |
| `warningForeground` | `#1B1C1A` | Dark ink on warning |
| `errorText` | `#9E3934` | Validation error text on a light surface |
| `destructive` | `#B5443E` | Destructive action fill |
| `destructiveHover` | `#9E3934` | Destructive hover fill |
| `destructiveForeground` | `#F4F1EA` | Warm White ink on destructive |
| `border` | `#C8C7C0` | Structural `1px` hairline derived from Soft Grey |
| `input` | `#FFFFFF` | Input control background |
| `ring` | `#4E6B56` | Keyboard / pointer focus ring |
| `backdrop` | `#27292699` | Modal backdrop scrim |

The [UI Kit tests](../../tools/tests/test_uikit_parity.mjs) check a minimum contrast ratio of 4.5 to 1 for normal text in these foreground and background pairs, including button hover fills. Use the errorText token for a text warning on a surface and destructiveForeground for the text on a destructive button. Test opacity, gradients and overlapping layers separately in the target window.

## 2. Scale Tokens

```json
{
  "radius": { "none": 0, "sm": 2, "md": 4, "lg": 6, "full": 9999 },
  "spacing": { "0": 0, "1": 4, "2": 8, "3": 12, "4": 16, "6": 24, "8": 32 },
  "fontSize": { "xs": 11, "sm": 13, "base": 14, "lg": 16, "xl": 20 },
  "borderWidth": { "none": 0, "hairline": 1, "focus": 2 }
}
```

## 3. Clean-Break Implementation Mapping

1. [`packages/ui-kit/tokens.ts`](../../packages/ui-kit/tokens.ts) (re-exported by [`packages/ui-kit/tokens.js`](../../packages/ui-kit/tokens.js)) is the single JS/TS realization of these tokens and must not retain old Slate/Blue hex constants.
2. The [Foundation workspace](../../apps/foundation/app.tsx) has its own dark and light palettes for [#167](https://github.com/tims-SP/Cavetto/pull/167). Its paper colors are `#0B0B0D` and `#FFFFFF`. Component states use the selected palette.
3. Explicit [Scene](../specs/scene-and-host.md) colors determine the rendered theme. The [Rune](../specs/rune-backend.md) [renderer](../../crates/cavetto-rune-host-renderer/src/renderer.rs) provides fallback colors for unspecified values. Set the surface and foreground together when defining dark controls.
