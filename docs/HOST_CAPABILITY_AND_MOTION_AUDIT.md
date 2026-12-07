# Host Capability & Presentation Audit (Rendering P0.1/P0.6 + Motion M0)

- **Status:** Source-verified audit against pinned Zed GPUI `v1.30.2` (`.zed-source` commit `610ea4b8de`)
- **Scope:** Unified gate merging [Rendering Roadmap P0.1/P0.6](./RENDERING_CAPABILITY_ROADMAP.md) and [Motion Architecture M0](./MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md)
- **Authoritative Host files:** [`contract.rs`](../crates/cavetto-scene-mutation/src/contract.rs), [`host_state.rs`](../crates/cavetto-gpui-host-renderer/src/host_state.rs), [`renderer.rs`](../crates/cavetto-gpui-host-renderer/src/renderer.rs)

---

## 1. Pinned Zed GPUI `v1.30.2` Capability Matrix (P0.1 + P0.6)

| Capability | Zed `v1.30.2` Source Evidence | Cavetto Current State | Classification | Action |
|---|---|---|---|---|
| **Linear gradient** | `gpui::linear_gradient(angle, from, to)` + `LinearColorStop` (`crates/gpui/src/color.rs:865-888`) | `VisualProps.background` only parses solid `RgbaColor` | **Host mapping** | Add typed `LinearGradient` background in `VisualProps` & map in `renderer.rs` |
| **Radial gradient** | Absent in `gpui::color` (`BackgroundTag` only has Solid / LinearGradient / PatternSlash) | None | **Unsupported in v1.30.2** | Report explicit `DiagnosticCode::UnsupportedProperty` if requested |
| **Box shadow** | `gpui::BoxShadow` (`offset`, `blur_radius`, `spread_radius`, `inset`, `color`) on `StyleRefinement::box_shadow` (`style.rs:349`) | `renderer.rs:756` hardcodes `.shadow_lg()`; `VisualProps` has no shadow field | **Host mapping** | Add `BoxShadowSpec` / `boxShadow` in `VisualProps` & map to `StyleRefinement::box_shadow` |
| **CustomPaint / Path** | `Window::paint_path(path, color)` + `PathBuilder::{fill, stroke, move_to, line_to, curve_to, close, build}` (`window.rs:5170`, `path_builder.rs:63-284`) | `PaintCommand` defines `Rect`, `Line`, `Text`; `renderer.rs:705` renders only `Rect` | **Host mapping + bounded extension** | Render `Line`, `Text`, and add bounded `PaintCommand::Path` via `PathBuilder` |
| **Text rendering mode** | `TextRenderingMode::{PlatformDefault, Subpixel, Grayscale}` + `App::set_text_rendering_mode` (`platform.rs:2967`, `app.rs:1957`) | Not exposed by Host | **Host / App config mapping** | Map optional Host/App config (`textRenderingMode`) on startup/root |
| **2D Transform** | `TransformationMatrix` (`scene.rs:815`) ONLY applies to `MonochromeSprite` / `SubpixelSprite` / `paint_svg` (`scene.rs:439-445`) — **NOT** `Quad`, `Div`, or hitboxes | None | **Single sprite/SVG reuse; subtree transform is a core gap** | Keep subtree transforms frozen in P1; expose single-node presentation animations on layout/paint props supported by `Div`/`Style` |
| **Tween & Spring Animation** | `Animation`, `AnimationExt::{with_animation, with_animations, with_spring}`, `SpringConfig::step` analytic velocity-preserving retargeting (`elements/animation.rs`, `spring.rs:43`), `App::reduce_motion` | `AnimationCommand` stored in `Scene`; `sync_with_scene()` unconditionally resets `started_at = now, paused = false`; `renderer.rs` never samples or applies track values | **Host bug + Host mapping** | Fix `sync_with_scene()` track reconciliation; implement real sampler + `request_animation_frame()` driving `opacity` / `width` / `height` / `padding` / `radius` / `background` / `color` |
| **Offscreen render targets / backdrop filter / shader graph** | `Window::paint_layer` (`window.rs:4911`) is ordering/stacking only; no generic filter/backdrop target API | None | **Core gap (Frozen P1)** | Keep frozen under `Architectural Geometric + Flat` |

---

## 2. Motion M0 Declaration-to-Frame Audit & Bug Analysis

### Current Broken Pipeline

1. JS emits `["animate", nodeId, trackId, spec]` (`shared/scene.js`) -> `Scene::animations()` stores `AnimationCommand` (`contract.rs:390`).
2. Every frame `render_scene_tree` calls `HostStateTable::sync_with_scene(scene, cx)` (`host_state.rs:89`).
3. **Defect (`host_state.rs:147-158`)**: `sync_with_scene()` loops over `scene.animations()` and unconditionally executes `entry.animations.insert(tid, AnimationTrackRuntime { command, started_at: now, paused: false })`. Any re-render resets `started_at` to `now` and clears `paused`!
4. **Missing execution**: `render_node()` never reads `entry.animations`, never computes eased/spring progress, never updates effective `VisualProps` / `LayoutProps`, and never calls `window.request_animation_frame()` while tracks are active.
5. **Exit retention gap (`host_state.rs:103-109`, `renderer.rs:147-168`)**: `ClosingOverlaySnapshot` captures only `title: String` with hardcoded `0.45` opacity instead of sampling an actual exit transition track.

### Fixed Reconciliation Semantics (Authoritative Rule)

- Preserve existing `AnimationTrackRuntime` when `(node_id, track_id)` already exists and the incoming `AnimationCommand` matches the active command (`command == existing.command` and same `action`).
- Handle `AnimationAction` explicitly:
  - `Start`: create or retarget track; for `Spring`, preserve current `(position, velocity)` via `SpringConfig::step` instead of resetting to `from`!
  - `Pause`: record frozen elapsed/state and set `paused = true` without overwriting `started_at`.
  - `Resume`: shift `started_at` forward by pause duration and set `paused = false`.
  - `Cancel`: remove track (revert to base `Scene` property).
  - `Finish`: snap to `to` (with velocity `0.0`) and mark completed.
- While any active non-paused track exists on a frame, `render_node` / `render_scene_tree` calls `window.request_animation_frame()` so GPUI schedules the next frame without any per-frame Scene mutation or Hermes callback.

---

## 3. H01–H20 Motion Hard-Case Feasibility Matrix (Summary)

| Hard-Case Group | Zed `v1.30.2` Feasibility | Required Architecture / Boundary |
|---|---|---|
| **H01–H02 Shared Element / Container Transform** | Feasible at Host `Presentation Scene` layer via bounds capture (`HostStateTable::bounds_by_node`) + `deferred()` flight proxy | Requires a transition-owned proxy layer in `cavetto-gpui-host-renderer` (outliving removed source subtree); deferred to `cavetto-motion` M1/M2 |
| **H03–H04 Edge-Back / Predictive Back** | Partial (pointer capture + `deferred` overlay bounds in GPUI; OS system edge gestures belong to native `gpui_ios` / `cavetto-gpui-android-backend`) | Must preserve OS gesture precedence (`PHILOSOPHY.md §5`); desktop/Web gesture replay uses Host pointer trajectory |
| **H05–H07 Layout FLIP / VirtualList / Nested Scroll** | `bounds_by_node` + `ScrollHandle` exist in `HostStateTable` | Layout reflow interpolation requires layout-vs-effective presentation separation (`M1/M2`) |
| **H08–H09 Spring Interruption / Multi-touch** | **Directly supported** by Zed `SpringConfig::step` & `step_ramp` (`spring.rs:43-80`) | Land velocity-preserving Spring retargeting immediately in `HostStateTable` |
| **H10–H12 Choreography / Path Morph / 2D-3D Transform** | Timeline sequencing feasible in `cavetto-motion`; **2D/3D subtree transform unsupported on `Div`/`Quad` in `v1.30.2`** | Scalar/layout/color/bounds interpolation first; subtree transforms & path morphing gated behind frozen `P1` |
| **H13–H20 Compositor Effects / Text / Adaptive / Reduced Motion** | `App::reduce_motion` native; compositor blur/masks unsupported (`P1/P2` frozen) | Honor `reduce_motion` immediately (snap `Finish` for oneshot tracks); freeze blur/mask transitions |

---

## 4. Immediate Implementation Order (Phase 2 Execution)

1. **Fix animation lifecycle & add real Tween + Spring sampling** in `host_state.rs` & `renderer.rs` + `window.request_animation_frame()`.
2. **Expose native P0 visual primitives** in `contract.rs` & `renderer.rs`: linear gradients, `BoxShadow`, `PaintCommand::{Line, Text, Path}`, and `TextRenderingMode`.
3. **Wire minimal P2 Focus contract** (`FocusProps`, `FocusScope` trapping & `restore_focus_node` on `OverlayScope`, `Tab`/`Esc` handling) in `contract.rs` & `renderer.rs`.
4. **Clean-Break Brand Token Alignment**: replace temporary Slate/Blue tokens in `packages/ui-kit/tokens.js` and `renderer.rs` defaults with Design System P1 tokens (`TOKENS.md`).
5. **Verify on Web Preview (`cavetto-web-bridge` + `cavetto-dev` CLI) and Native Host (`cavetto-dev-host`)**.
