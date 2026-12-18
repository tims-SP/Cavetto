# FTR-SCN-006 — GPUI Compositor, 2D Subtree Transform & Content/Backdrop Blur (G1–G6)

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-SCN-006`)
- **Domain:** [`Scene & Rendering`](../domains/scene-rendering.md)

> Do not duplicate status, dependency lists, component paths, or CI evidence tables in this file; [`catalog.json`](../catalog.json) is the sole source of truth for metadata.

## 1. Purpose

Extend [Zed GPUI](../../specs/gpui-backend.md) [`v1.30.2`](../../specs/gpui-backend.md) reproducibly via [`tools/patch_zed_compositor.py`](../../../tools/patch_zed_compositor.py) with isolated offscreen compositor layers, Porter-Duff group opacity, true dual-source CSS premultiplied `Multiply`/`Screen` blending, synchronized 2D subtree affine transforms + inverse hit-testing, and `ContentBlur` / `BackdropBlur` (`Auto`, `GaussianSeparable`, `DualKawase`) controlled from app props or DevTools runtime overrides.

## 2. Behavior & Contracts

1. **Isolated Offscreen Groups & Blending (G2)**:
   - `CompositorLayer` renders subtrees into premultiplied pooled textures managed by a 64 MiB bucketed LRU `RenderTargetPool` (`RENDER_ATTACHMENT | TEXTURE_BINDING | COPY_SRC | COPY_DST`).
   - `CompositorBlendMode::{Normal, Multiply, Screen}`: `Normal` composites via Porter-Duff `over`; `Multiply` and `Screen` capture the underlying parent region into `@group(1) @binding(3) var t_backdrop` when `[Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene)::needs_backdrop_capture()` is true and execute CSS premultiplied dual-source equations through a replace pipeline using a `1x1` dummy fallback texture when `Normal`.
2. **2D Subtree Transforms & Inverse Hit-Testing (G3)**:
   - `Window::with_element_transform` feeds cumulative 2D affine transforms onto `Hitbox.transform` and `[HostStateTable](../../../crates/cavetto-gpui-host-renderer/src/host_state.rs::HostStateTable::compositor_telemetry_snapshot)::transforms_by_node`; `RenderedFrame::hit_test` and `hit_test_nodes_with_transforms` invert coordinates so transformed interactive nodes hit only at their transformed visual region.
   - `MotionDomain` `Transform2D` tracks and pointer-drag arbitration integrate smoothly across mid-flight interruptions.
3. **Content & [Backdrop Blur](../../specs/gpui-backend.md) (G4–G5)**:
   - Both `GaussianSeparable` and `DualKawase` remain first-class implementations. Applications emit a unified blur intent (`CompositorBlurAlgorithm::Auto` by default), resolved dynamically at render time while allowing DevTools (`cavetto-dev render blur-algorithm <auto|gaussian|dual_kawase>`) and `cavetto-dev render stats` to override and observe `CompositorTelemetry`.
   - `BackdropBlur` + `BackdropTint` capture prior parent texture pixels before compositing the panel (`LoadOp::Load`), preventing self-feedback loops across frames or scroll offsets.

## 3. Cross-Platform Truth & Acceptance Boundary (G6)

- WebGL2 (`gpui_wgpu` WASM) avoids storage buffers and hardware dual-source blending, packing all compositor parameters in a 192-byte 16-byte-aligned uniform buffer (`CompositorPassParams`).
- Native `gpui_windows` (DirectX 11) and `gpui_apple` (Metal) must expose matching capability flags (`RendererCapabilities::for_host_platform()`) only once native shader passes compile and pass real pixel + hit-test checks on their own platform runners; unverified backends remain explicitly `unsupported`.
