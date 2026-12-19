# FTR-SCN-006 — Rune composition, subtree transforms and blur

[Catalog record](../catalog.json) · [Scene & Rendering](../domains/scene-rendering.md) · [Rune integration](../../specs/rune-backend.md)

## Contract

An application describes visual intent using [Scene properties](../../specs/scene-and-host.md) and [Motion](../../specs/motion.md). The [Host renderer](FTR-SCN-002-cavetto-rune-host-renderer.md) must report which effects a target can draw and interact with correctly. A recognized property, enabled dependency feature or supported motion track establishes only that layer’s behavior. Previous backend results remain historical.

## Required behavior and failure cases

1. **Capability and resource checks (G1).** Report unsupported operations explicitly. Apply size limits before allocating offscreen targets. Bound memory use, release temporary resources and handle resize, loss of surface and repeated frame capture without reusing stale content.
2. **Isolation and blending (G2).** Paint a group in document order, then apply group opacity once. Overlapping children inside that group must preserve their relative opacity. Composite premultiplied colors using Porter–Duff source-over for normal blending. For Multiply and Screen, test partially transparent foregrounds and backgrounds against the expected color and alpha. Preserve nested clipping and exclude unrelated siblings.
3. **Transforms and input (G3).** Accumulate affine transforms through the subtree. Keep painted bounds, accessibility geometry and clipping consistent. Resolve pointer coordinates with [TransformMatrix2d::inverse_apply](../../../crates/cavetto-scene-mutation/src/ui_backend.rs::TransformMatrix2d::inverse_apply). Reject singular matrices for hit testing. Verify clicks at the transformed position and misses at the old position, including nested scroll and drag capture. Cancel, interrupt and resume [motion trajectories](../../../crates/cavetto-rune-host-renderer/src/trajectory.rs::replay_trajectory) without discontinuities or orphaned capture.
4. **Content blur (G4).** Filter the isolated subtree, respecting coverage beyond the source edge and the final clip. The control behind a blurred foreground must remain sharp outside the affected region.
5. **Backdrop blur (G5).** Sample only the underlying parent content painted up to the panel. Keep the panel’s own text sharp. Apply tint and clipping in the correct order. Moving the panel or scrolling behind it must reveal the new backdrop without sampling the panel itself or its previous frame.

## Platform acceptance (G6)

For each target, record the selected rendering path, device, scale, surface size, effect parameters and a control capture. Compare pixels at overlap boundaries, with a transparent backdrop, at clip edges and during motion. Exercise real inputs before and after each transform. Include a negative case that would pass if only a bounding box moved or only the image moved.

The [motion capability tests](../../../crates/cavetto-motion/src/lib.rs::compositor_transform2d_and_blur_capabilities_and_tracks) and [matrix inverse tests](../../../crates/cavetto-scene-mutation/src/ui_backend.rs::transform_matrix_2d_inverts_translation_and_scale_and_rejects_singular) cover deterministic prerequisites. Each platform still needs matching Rune pixel and interaction evidence before the product can advertise an effect. An unavailable effect must leave controls accessible and report the limitation to the caller.
