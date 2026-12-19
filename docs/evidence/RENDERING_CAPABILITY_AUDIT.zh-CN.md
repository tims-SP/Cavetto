# Cavetto Rendering Capability Audit (P0.1)

- **Status:** Audit complete for the pinned GPUI baseline and current Host mapping; follow-up tasks are separated from existing implementation.
- **Owning domain:** `DOM-SCN` — Scene & Rendering
- **Task:** [#61 Rendering / GPUI P0.1](https://github.com/tims-SP/Cavetto/issues/61)
- **Baseline:** `.zed-source` pinned to Zed GPUI `v1.30.2`, commit `610ea4b8de1c6e887f03563f067278002f41256e`
- **Related:** [RENDERING_CAPABILITY_ROADMAP.md](../specs/scene-and-host.md), [UI_BACKEND_ARCHITECTURE.md](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/docs/specs/gpui-backend.md), [GPUI_UPSTREAM_INTEGRATION_PLAN.md](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/docs/specs/gpui-backend.md)

## 1. Scope and method

This audit checks the actual pinned GPUI source and Cavetto's current Scene/Host contract rather than assuming a capability is missing because it has no CSS name. It covers the P0.1 categories:

- gradients
- shadows
- paths and custom paint
- clipping
- transforms
- offscreen render targets
- texture sampling
- shaders / materials
- text rasterization controls (supporting P0.5)

Classifications used in the matrix:

| Label | Meaning |
|---|---|
| `reuse` | Pinned GPUI already provides a usable primitive; Cavetto can call it directly. |
| `Host mapping` | GPUI provides the primitive and Cavetto's Scene/Host contract currently exposes or maps it. |
| `minimal GPUI extension` | GPUI has an internal implementation or adjacent primitive, but a bounded extension is needed for general use. |
| `unsupported` | No faithful implementation exists in the pinned baseline; report a diagnostic instead of silently approximating. |

Renderer files inspected:

- `crates/gpui/src/window.rs`, `scene.rs`, `style.rs`, `color.rs`, `path_builder.rs`, `platform.rs`
- `crates/gpui_wgpu/src/wgpu_renderer.rs`, `shaders.wgsl`, `shaders_storage.wgsl`, `shaders_webgl.wgsl`
- `crates/gpui_apple/src/metal_renderer.rs` (macOS / iOS Metal)
- `crates/gpui_windows/src/directx_renderer.rs`, `shaders.hlsl` (Windows DirectX 11)
- `crates/gpui_web/src/` (WebGPU / WebGL2 via `gpui_wgpu`)

Cavetto files inspected:

- `crates/cavetto-scene-mutation/src/contract.rs` — typed `VisualProps`, `PaintCommand`, diagnostics
- `crates/cavetto-gpui-host-renderer/src/renderer.rs` — GPUI element/primitive mapping
- `crates/cavetto-gpui-host-renderer/src/host_state.rs` — host capability and text-mode state
- `crates/cavetto-motion/src/value.rs` — `RendererCapabilities` and motion channels
- `crates/cavetto-gpui-host-renderer/tests/compositor_gpu.rs`, `visual_golden.rs`, `clip_hit.rs`, `motion_resync.rs`
- `crates/cavetto-scene-mutation/src/lib.rs` — contract parsing/diagnostics tests

## 2. Backend availability matrix

Cavetto's pinned GPUI baseline contains the G2–G5 compositor patches; the platform capability declarations in `crates/cavetto-motion/src/value.rs` are authoritative for the active compile target.

| Capability | WGPU (Linux, Android, Web) | Metal (macOS, iOS) | DirectX 11 (Windows) |
|---|---|---|---|
| Solid/linear-gradient quad | Yes (`fs_quad` / `shaders.wgsl`, `shaders.hlsl`, Metal quad pipeline) | Yes | Yes |
| Path fill/stroke | Yes (`vs_path_tile` / `fs_path_tile`) | Yes | Yes |
| Drop/inset shadow | Yes (`shadows` pipeline) | Yes (`shadows_pipeline_state`) | Yes (`shadow_pipeline`) |
| Rectangular / rounded clipping | Yes (`ContentMask`, corner radii) | Yes | Yes |
| 2D transforms + hitbox sync | Yes (`TransformationMatrix`, `with_element_transform`) | Yes | Yes |
| Isolated compositor layer / group opacity | Yes (`CompositorLayer`) | Yes | Yes |
| Content blur (Gaussian / Dual Kawase) | Yes | Yes | Yes |
| Backdrop blur + tint | Yes, non-feedback capture | Yes | Yes |
| Blend modes `Normal`/`Multiply`/`Screen` | Yes | Yes | Yes |
| Public custom render-target handle | No; internal pool only | No; internal pool only | No; internal pool only |
| Arbitrary custom shader/material | No | No | No |

The matrix is also exercised by `crates/cavetto-motion/src/lib.rs::compositor_transform2d_and_blur_capabilities_and_tracks`; GPU behavior is covered by `crates/cavetto-gpui-host-renderer/tests/compositor_gpu.rs`, including `g2_*` (group opacity / blend isolation), `g3_*` (transform/raster/hit testing), `g4_*` (content blur), `g5_*` (backdrop blur), and `metal_g2_g5_compositor_and_blur_parity` / `dx11_g2_g5_compositor_and_blur_parity`.

## 3. Required P0.1 capability matrix

| Category | Pinned GPUI API / source evidence | Current Cavetto Host use | Classification | Limitations / gap | Proof |
|---|---|---|---|---|---|
| Linear gradient | `gpui::linear_gradient` + `BackgroundTag::LinearGradient` (`crates/gpui/src/color.rs`); two `LinearColorStop`s; shaders decode tag `1u` (`shaders.wgsl`, `shaders.hlsl`) | `VisualProps.gradient` (`LinearGradientSpec`); parsed from `gradient` / `linearGradient`; mapped in `renderer.rs::to_gpui_gradient` into `StyleRefinement.background`; motion channel `LinearGradient` maps first/last stops | `Host mapping` | Only two stops and linear angle; no multi-stop or radial form. This matches pinned GPUI's `Background` layout, so multi-stop support is a bounded GPUI extension if needed later. | Contract parse test: `rendering_p0_gradient_shadow_path_spring_and_focus_props_parse_cleanly`; compile path in `cavetto-gpui-host-renderer`; headless pixel golden `linear_gradient_renders_distinct_endpoint_colors` verifies distinct endpoint colors render through the gradient path. |
| Radial gradient | No radial structure in `Background` / `BackgroundTag`; only `Solid`, `LinearGradient`, `PatternSlash`, `Checkerboard` | `radialGradient` is rejected with `DiagnosticCode::UnsupportedProperty` and explanation "unsupported in pinned GPUI v1.30.2" | `unsupported` | Core gap if radial gradients become required; must not silently render as a solid fill. | Contract diagnostic test asserted in `rendering_p0_gradient_shadow_path_spring_and_focus_props_parse_cleanly` |
| Box shadow | `gpui::BoxShadow` (`style.rs`): color, offset, `blur_radius`, `spread_radius`, `inset`; `Window::paint_drop_shadows` / `paint_inset_shadows` (`window.rs`); backend shadow pipelines in WGPU/DX11/Metal | `VisualProps.box_shadow: Vec<BoxShadowSpec>` parsed from `boxShadow` / `shadow`; mapped via `to_gpui_shadows` into GPUI `box_shadow`; motion channel `BoxShadow` updates a single shadow | `Host mapping` | Multiple shadows preserve input order. Shadow blur is element SDF blur, separate from content blur and backdrop blur (see below). | Contract parse test covers one shadow; backend pipelines compile; pixel golden `box_shadow_renders_outside_card_shadow` verifies outside-card dark shadow pixels while the card interior stays unshadowed. |
| Element texture/content blur | `CompositorLayer.content_blur_radius` + `content_blur_algorithm`; `CompositorBlurAlgorithm::{Auto, GaussianSeparable, DualKawase}` | `VisualProps.content_blur` / `blur_algorithm`; `MeasuredControl` builds `CompositorLayerSpec`; `renderer.rs` maps `Gaussian`/`DualKawase`; host-side override in `HostState` | `Host mapping` | Requires compositor layer support; only selected when `needs_compositor` is true. | `g4_content_blur_gaussian_vs_dual_kawase_and_crisp_sibling`, `g4_auto_blur_selection_and_devtools_override` |
| Backdrop blur | `CompositorLayer.backdrop_blur_radius` + `backdrop_tint`; non-feedback capture in WGPU/DX11/Metal compositor | `VisualProps.backdrop_blur` / `backdrop_tint`; same `CompositorLayerSpec` path | `Host mapping` | Distinct from element shadow blur; backdrop captures underlying target and prevents feedback. | `g5_backdrop_blur_softens_underlying_boundary_without_feedback`, `g5_backdrop_blur_scroll_offset_updates_output` |
| Paths | `gpui::PathBuilder` / `Path` (`path_builder.rs`) over `lyon_path`; `PathStyle::{Fill, Stroke}` with `StrokeOptions::{line_width, line_cap, line_join, miter_limit}`, fill rule, dash array; `Window::paint_path` | `PaintCommand::Path { ops, fill, stroke_width, color, line_cap, line_join, miter_limit, dash, fill_rule }` with `PathOp::{MoveTo, LineTo, CurveTo, CubicTo, Close}`; `render_custom_paint` maps stroke caps/joins/miter/dash and fill rules, calls `paint_path` | `Host mapping` | A single command can fill and stroke the same path (`fill: true` plus positive `stroke_width`); path clipping is not exposed (see clipping row); values are sanitized (`stroke_width >= 0.5`, finite dash lengths, `miter_limit >= 1`). | Contract parse test covers quadratic + cubic path with cap/join/dash/fill rule; `visual_golden.rs::custom_paint_primitives_render_expected_pixels` asserts filled path and even-odd hole pixels plus a stroked cubic/dashed path in the same scene |
| Clipping (rect / rounded) | `Style::overflow` / `overflow_mask`, `ContentMask`, `Window::with_content_mask`; rounded corner radii on quads and compositor layers | `LayoutProps.clip` / `overflow`; `MeasuredControl.clip_to_bounds`; normal GPUI clipping for `overflow_hidden`; uniform `radius` and per-corner `cornerRadii` mapped into style refinements and rounded compositor corner clips | `Host mapping` | Rectangular/rounded clipping only. No arbitrary path clip or alpha mask. | `clip_hit.rs` covers clipping and transformed hit boxes; contract parse + renderer mapping tests cover per-corner radii; `g2_*` covers rounded isolated layer clipping indirectly |
| Clipping (path / alpha mask) | No path clip primitive in `ContentMask`; `Path` is painted, not used as a mask; no generic layer mask API | Not exposed | `unsupported` | Requires a new GPUI mask pass/extension; tracked as P1.9, not a Host parse-only task. | Source audit: `ContentMask` is a rounded rectangle; no mask shader/API |
| 2D transforms | `TransformationMatrix`, `Window::with_element_transform`, `element_transform`, `HitboxClip`; `CompositorLayerSpec.transform`; `scene.rs` sprite transforms | `VisualProps.transform_2d` parsed with translate/rotate/scale/skew/origin; `compute_gpui_transform`; `MeasuredControl` applies it to prepaint hitbox path and compositor layer; motion channel `Transform2D` updates it | `Host mapping` | Single-node 2D only. 3D transforms return an explicit unsupported diagnostic. Subtree transform/hit-test behavior is limited to what the compositor layer and element transform stack provide; P1.8 remains the place for generalized subtree semantics. | `g3_2d_transform_gpu_raster_and_real_gpui_window_hit_test`, `g3_motion_transform_interruption_and_pointer_drag_in_gpui_window`, `clip_hit.rs` |
| Custom paint (rect / line / text / path) | `canvas` element, `Window::paint_quad`, `paint_path`, `TextSystem::shape_line` + `ShapedLine::paint` | `NodeCategory::CustomPaint`; `PaintCommand::{Rect, Line, Text, Path}`; `paintCommands` parsed from scene attrs; `render_custom_paint` maps all four | `Host mapping` | Bounded to declared command set and `PathOp`; no SVG/CSS path parser, no arbitrary font fallback control; path caps/joins/miter/dash/fill rules map from the typed contract; single-command fill+stroke remains a bounded extension. | Contract parse tests cover `Path` with cap/join/dash/fill rule; Text covered by pixel golden `custom_paint_text_renders_ink_pixels`; Rect/Line/Path covered by `custom_paint_primitives_render_expected_pixels` |
| Offscreen render targets | Internal compositor target pool in WGPU/DX11/Metal (`CompositorLayer`, target reuse/eviction telemetry in `CompositorTelemetry`); `PlatformHeadlessRenderer::{render_scene_to_image, render_scene}` under test/headless features; public `RenderTarget` / `RenderTargetDescriptor` / `RenderTargetRegion` in `cavetto-gpui-host-renderer::render_target` | `MeasuredControl` invokes `paint_compositor_layer` for group opacity/transform/blur/backdrop/blend; `RendererCapabilities.supports_compositor_layers` gates it; headless `render_scene_to_render_target` validates size/scale/format and returns an owned RGBA8 target with region capture | `minimal GPUI extension` | Typed reusable lifecycle, pixel-format, region-capture and sampling contract is available for offscreen/readback targets; exposing an application-visible GPU-pool handle directly in Scene/Host remains future work. Host mapping already covers compositor layers needed by P0. | `render_target::tests::descriptor_validates_dimensions_scale_and_byte_length`, `region_capture_preserves_pixels_and_descriptor`; `g2_group_opacity_porter_duff_isolation_and_pool_reuse`; `CompositorTelemetry` fields include reused/evicted targets and pool bytes |
| Group opacity / layer isolation / blend | `CompositorLayer.opacity`, `blend_mode: CompositorBlendMode::{Normal, Multiply, Screen}`, `content_mask`, corner radii; backend compositor pipelines | `VisualProps.group_opacity`, `blend_mode`; mapped in `renderer.rs`; distinct from per-node `opacity` which remains normal element opacity | `Host mapping` | Supported blend set has only three modes; other blend modes (e.g. overlay/color-dodge) are rejected by parser diagnostics. | `g2_group_opacity_porter_duff_isolation_and_pool_reuse`, `g2_dual_source_multiply_and_screen_blending` |
| Texture sampling | Atlas-backed images (`Image` / `img`, `AtlasTextureKind`), `paint_image`, `paint_surface`, `img` object-fit; compositor backdrop sampling is internal; public CPU sampling via `RenderTarget::sample` + `TextureSampler` (`Nearest`/`Bilinear`, `ClampToEdge`/`ClampToTransparent`) | Scene `img` element + base64/data-uri decode; `objectFit`; backdrop blur path uses internal capture; `RenderTarget` exposes normalized UV sampling and explicit capture regions | `minimal GPUI extension` | Public reusable sampling contract exists for captured targets; no general node-to-texture sampler in Scene/custom materials yet. Image rendering itself is reusable. | `render_target::tests::nearest_sampling_and_address_modes_are_deterministic`, `bilinear_sampling_interpolates_texel_centers`; compositor backdrop tests verify internal non-feedback capture |
| Shaders / materials | Fixed shader pipelines: WGPU `shaders.wgsl`/`shaders_webgl.wgsl` (quad, shadow, path tile, underline, mono/poly sprite, surface, compositor), DX11 `shaders.hlsl`, Metal `metal_renderer.rs` pipelines. No public custom material/shader registration API | None exposed; Host maps to fixed primitives only | `unsupported` (for arbitrary custom shaders); built-ins are `reuse` | A bounded built-in material contract over existing compositor passes is P1.5; arbitrary user shader code is explicitly out of scope. | Source audit; shader entry points listed in `shaders.wgsl` (`vs_shadow`, `vs_path_tile`, `vs_compositor`, etc.) and Metal/DX11 pipeline builders |
| Text rendering mode | `TextRenderingMode::{PlatformDefault, Subpixel, Grayscale}` and `App::set_text_rendering_mode` (`platform.rs`, `app.rs`) | `VisualProps.text_rendering_mode` parsed from `textRenderingMode`; root node value applied via `cx.set_text_rendering_mode` in `render_scene_tree`, cached in `HostState.last_text_rendering_mode` | `Host mapping` | Application/root-level configuration only, matching GPUI; not per-node rasterization. Platform availability/subpixel conflicts remain documented constraints; no host test yet verifying the setter reaches the real window. | Contract parse test asserts `Grayscale`; host integration golden `root_text_rendering_mode_propagates_and_renders_ink` verifies the cached host state and rendered ink; when the fragment wrapper carries no visual prop, the renderer falls back to the top-level element child's `textRenderingMode`. |

## 4. P0.6: Transform and animation execution audit

Cavetto's motion path is: Scene mutation/motion command → `MotionDomain` track → `HostState::resolved_node_channels` → `render_scene_tree` property override → GPUI element/style or `CompositorLayerSpec`.

### 4.1 Transform and visual property execution

| Motion channel | Host execution | Status |
|---|---|---|
| `Transform2D` | Overrides `VisualProps.transform_2d`; applied to element hitbox path and `CompositorLayerSpec.transform` | Executed; tested by `g3_*` and `clip_hit.rs` |
| `Opacity` | Overrides `VisualProps.opacity` (element opacity) | Executed |
| `Background` / `Color` / `BorderColor` | Overrides solid visual props | Executed |
| `LinearGradient` | Overrides first/last gradient stops | Executed for two-stop linear gradient only |
| `BoxShadow` | Overrides a single shadow | Executed for single shadow |
| `Width` / `Height` / `Left` / `Top` / `Rect` / `Size` / `Point` / `Padding` / `Gap` | Overrides `LayoutProps` | Executed |
| `CornerRadius` / `CornerRadii` | `CornerRadius` overrides uniform `VisualProps.radius`; `CornerRadii` overrides `VisualProps.corner_radii` in `[top_left, top_right, bottom_right, bottom_left]` order | Executed across style, quad/box path and compositor corner clip; per-corner precedence over uniform radius is tested |
| `BorderWidth` / `FontSize` | Overrides visual props | Executed |
| `ContentBlur` / `BackdropBlur` | Override `VisualProps.content_blur` / `backdrop_blur`; routed through `CompositorLayerSpec` | Executed |
| `Transform3D` | Capability reports `supports_transform_3d: false`; parser emits unsupported diagnostic | Not executed |
| `PathProgress` / `ClipRect` | `PathProgress` writes the resolved `PathOps` segments into `VisualProps.motion_path` and replaces custom-paint `Path` command ops; `ClipRect` writes a node-relative `[x, y, width, height]` mask into `VisualProps.clip_rect`, applied as a GPUI `ContentMask` in `MeasuredControl` (and custom-paint canvases) | Executed at the host; unit tests cover channel-to-visual application, mask bounds, path-op conversion and a deterministic MotionDomain clip-rect tween. Path clipping / arbitrary alpha masks remain unsupported |
| `ScrollOffset` / `ZIndex` / `NumericValue` | Domain tracks exist; no matching renderer override in `render_scene_tree` for visual properties | Incomplete execution / domain-only |
| `CompositorLayer` group opacity / blend / blur from static `VisualProps` | Mapped in `MeasuredControl` | Executed and GPU-tested |

### 4.2 Track control behavior

The motion domain implements `TrackControlOp::{Pause, Resume, Cancel, Finish, Seek}` in `crates/cavetto-motion/src/domain.rs`; `Pause` advances the paused clock, `Resume` shifts `started_at_us` to avoid replay, `Cancel` marks the track cancelled, and `Finish` applies the terminal value. Host resync tests cover cancellation when a lagging mount drops a suffix (`motion_resync.rs::lagging_mount_cancels_once_without_replaying_dependent_suffix`).

**Deterministic Host coverage:** `crates/cavetto-gpui-host-renderer/tests/motion_resync.rs` now drives a visible single-node width tween through the Scene mutation/ingress path: `host_pause_resume_and_finish_tween_width_deterministically` verifies pause freezes the resolved width and resume continues from the paused value without replay; `host_cancel_removes_width_override_and_records_one_cancel` verifies cancel clears the Host override, stops frame demand and emits exactly one cancellation trace. Stored `MotionTrackDescriptor`s alone are not counted as implemented animation.

## 5. Summary: reuse vs Host mapping vs gaps

### Already reusable in pinned GPUI
- Linear gradient shader path (two stops, angle) on all three backends.
- Box shadow drop/inset primitives and shaders (offset/blur/spread/color).
- Path fill/stroke tessellation over `lyon_path` with caps/joins/dashes available at the builder level.
- Rectangular/rounded clipping and `ContentMask`.
- 2D affine transform stack with hitbox synchronization.
- Fixed built-in shader pipelines for quads, shadows, paths, text/atlas sprites, surfaces, and compositor layers.
- Text rendering mode API (`PlatformDefault`, `Subpixel`, `Grayscale`).
- Internal pooled offscreen compositor targets with telemetry across WGPU, DX11, and Metal.

### Already mapped by Cavetto Host
- Linear gradients, multiple box shadows, content blur, backdrop blur, group opacity, Normal/Multiply/Screen blending, 2D transforms, custom paint Rect/Line/Text/Path, clip flags, text rendering mode (root-level), and the compositor-layer path.

### Real remaining gaps / extensions (not silently emulated)
1. Radial/multi-stop gradients: unsupported in pinned GPUI `Background`; explicit diagnostic exists for radial input.
2. Path clipping and alpha masks: no GPUI mask pipeline; P1.9 work.
3. Arbitrary custom shaders/materials: no public GPUI contract; only bounded built-in materials should be considered in P1.5.
4. Public reusable offscreen `RenderTarget` handle and explicit capture/sampling contract: typed contract and CPU sampling are implemented for offscreen/readback targets; direct Scene/Host exposure of an application-visible GPU compositor-pool handle remains P1.1/P1.4 follow-up.
5. Path custom-paint caps, joins, miter, dash, fill rule and cubic curves are now mapped in the typed contract; single-command fill+stroke is also mapped.
6. Motion gaps listed in §4.1 (per-corner radii aggregation, `PathProgress`/`ClipRect` execution).
7. Pixel goldens now cover linear gradient, box shadow, root text rendering mode, and the custom-paint `Text` command under `tests/visual/settings/golden/linux/`; text-bearing goldens allow 0.065 mismatch ratio for host fallback font rasterization drift while semantic ink tests reject missing/unreadable text, and non-text goldens remain at 0.002. Custom-paint Rect/Line/Path now have a headless pixel regression (`custom_paint_primitives_render_expected_pixels`). Host-level deterministic animation pause/resume/finish/cancel tests are covered by `motion_resync.rs`.
8. Backends not covered by the current matrix if a future platform adapter uses an unpatched GPUI renderer: `RendererCapabilities::zed_v1_30_2()` intentionally reports `supports_compositor_layers: false` and related blur/transform flags false, which must remain the fallback declaration.

## 6. Follow-up task mapping

| Follow-up | Owner priority |
|---|---|
| Close Rect/Line/Path custom-paint pixel goldens; gradient, shadow, root text mode, and Text command are already closed | P0 test closure |
| Extend `PathOp`/`PaintCommand` stroke options only where pinned `PathBuilder` supports them | P0.4 bounded extension |
| Typed public render-target/sampling contract is implemented for offscreen targets; remaining: expose a Scene/Host-level GPU compositor-pool handle | P1.1 / P1.4 follow-up |
| Define a bounded built-in material contract; do not add arbitrary user shader execution | P1.5 |
| Add path clipping/mask pass to GPUI only when a concrete product effect requires it | P1.9 |