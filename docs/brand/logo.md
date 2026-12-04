# Cavetto Logo Standards

Status: Working master v0.2. These standards describe the current editable assets. Items explicitly marked provisional or under review are not final approval values.

## 1. Logo assets

The identity consists of three related assets:

- **Symbol:** E. Platform Frame.
- **Wordmark:** custom geometric uppercase lettering, `CAVETTO`.
- **Primary lockup:** symbol at left, wordmark at right.

The vertical lockup is a secondary composition. Use the supplied master files rather than rebuilding combinations by eye.

| Asset | Source |
|---|---|
| Primary symbol | [cavetto-symbol.svg](../../assets/brand/cavetto/logo/cavetto-symbol.svg) |
| Monochrome symbol | [cavetto-symbol-monochrome.svg](../../assets/brand/cavetto/logo/cavetto-symbol-monochrome.svg) |
| Reverse symbol | [cavetto-symbol-reverse.svg](../../assets/brand/cavetto/logo/cavetto-symbol-reverse.svg) |
| Custom wordmark | [cavetto-wordmark.svg](../../assets/brand/cavetto/logo/cavetto-wordmark.svg) |
| Monochrome wordmark | [cavetto-wordmark-monochrome.svg](../../assets/brand/cavetto/logo/cavetto-wordmark-monochrome.svg) |
| Horizontal lockup | [cavetto-lockup-horizontal.svg](../../assets/brand/cavetto/logo/cavetto-lockup-horizontal.svg) |
| Vertical lockup | [cavetto-lockup-vertical.svg](../../assets/brand/cavetto/logo/cavetto-lockup-vertical.svg) |
| Reverse lockup | [cavetto-lockup-reverse.svg](../../assets/brand/cavetto/logo/cavetto-lockup-reverse.svg) |

## 2. Symbol construction

- Source viewBox: `0 0 240 200`.
- Construction field: 240 × 200 units.
- Top plane extents: x=27…213, y=7…103.
- Open-frame extents: x=46…207, y=78…189.
- The top plane is one independent Sage Green filled path.
- The frame is one continuous Graphite open path.
- The opening faces upper-right; the frame is intentionally not a closed container.
- Both paths share one coordinate system and must retain their relative positions.

The combined silhouette, including its negative space, defines the mark. Assess optical balance on the combined symbol rather than centering each path independently.

## 3. Geometry and shape

The current master uses flat filled geometry.

Do not:

- close the open frame;
- move, scale, rotate, or transform the top plane and frame independently;
- stretch, skew, or rotate the complete mark;
- add bevels, protruding rims, decorative outlines, shadows, gradients, glow, or lighting effects;
- apply additional global corner rounding to the existing Bézier contours.

The contour radii and transitions are encoded in the SVG paths. Preserve those paths unless a new approved master replaces them.

## 4. Wordmark construction

- Text: `CAVETTO`.
- Source viewBox: `0 0 598 90`.
- Cap height: 78 units, from y=6 to y=84.
- All seven glyphs are authored as closed SVG paths.
- The wordmark has no live-font dependency.
- Optical x positions in the source master: `[0, 84, 172, 260, 344, 430, 516]`.

The C opening and A counter are intentional features. Do not replace the wordmark with a system font or recreate it from ordinary text. The wordmark is a display mark, not a complete typeface.

## 5. Logo combinations

- **Primary:** supplied horizontal lockup.
- **Secondary:** supplied vertical lockup.
- **Standalone:** symbol or wordmark where the context supports it.
- **Reverse:** supplied reverse artwork on a Graphite background.

Use the supplied lockup SVGs. Their component scale and placement are part of the artwork.

## 6. Clear space

The current working rule is at least 1X around a lockup. X is the nominal thickness of the frame in the approved master.

This rule is **provisional**. The exact measured X, lockup clear-space boxes, and any context-specific exceptions require final geometry approval.

Keep surrounding text, other logos, controls, and decorative elements outside the clear-space area.

## 7. Minimum size

The following values are test points, not approved minimum sizes:

- Symbol: 16, 20, 24, 32, 48, and 64 px.
- Wordmark: 80, 100, 120, and 160 px wide.

Do not claim a formal minimum size until the mark and wordmark have been inspected on actual displays and in rasterized exports. Use a larger version whenever the negative-space opening or custom letterforms become unclear.

## 8. Color variants

Use the supplied artwork:

- Primary: Sage Green top plane and Graphite frame.
- Monochrome: single-color mark.
- Reverse: Warm White artwork for dark backgrounds.

The supporting brand colors are defined in [Color System](color-system.md). Do not introduce them into the core mark without an updated approved asset.

## 9. Incorrect usage

Do not distort, recolor, reconstruct, or combine the official symbol and wordmark in ways that conflict with these standards. Do not add the wordmark to the app icon artwork.

Do not require independent third-party applications to display the Cavetto mark.

## 10. Validation status

The following remain open:

- optical balance of the upper plane and open frame;
- negative-space separation at small sizes;
- C/A/V and T/T wordmark spacing;
- E and O internal proportions;
- measured clear-space values;
- approved minimum-size values.

The current preview and size-test sheet are available in [previews](../../assets/brand/cavetto/previews/).
