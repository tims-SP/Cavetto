# G1 Donor Audit & Pinned Zed v1.30.2 Integration Matrix

- **Feature:** `FTR-SCN-006` — GPUI Compositor, 2D Subtree Transform & Content/Backdrop Blur (`G1–G6`)
- **Pinned Base:** `zed-industries/zed` tag `v1.30.2`, commit `610ea4b8de1c6e887f03563f067278002f41256e`
- **Donor Research Snapshots (reference only, never Cargo dependencies):**
  - GPUI-CE: `e31acc4802b8c30aec15ec9ed082029770c3bc32`
  - Sonora GPUI: `027d9dbe0f27eb0508e833b09f446667a9c797f6`
- **Provenance & Licensing:** Zed `gpui` / `gpui_wgpu`, GPUI-CE, and Sonora are Apache-2.0 licensed. All Cavetto extensions to `.zed-source` live strictly as reproducible, SHA-verified Python patchers in `tools/patch_zed_compositor.py` orchestrated by `tools/prepare_gpui_source.py` and `tools/upstream/gpui.toml` with Apache-2.0 provenance headers.

---

## 1. Pinned Zed `v1.30.2` Baseline Gap Verification

| Area | Verified Source Evidence in `.zed-source` (`610ea4b8de`) | Actual Capability in `v1.30.2` |
|---|---|---|
| `Scene` Layer Boundaries | `crates/gpui/src/scene.rs:41-46`, `151-164`; `window.rs:4911-4918` | `StartLayer` / `EndLayer` (`Window::paint_layer`) groups primitive `DrawOrder` ranges only; does **not** allocate offscreen render targets, isolate group alpha, or execute filter passes. |
| 2D Subtree Transforms | `crates/gpui/src/scene.rs:815-932`; `shaders.wgsl:186-191,1374-1396` | `TransformationMatrix` applies solely to `MonochromeSprite` / `SubpixelSprite` (`paint_svg`). `Quad`, `Shadow`, `Underline`, `PaintedPath`, `PolychromeSprite`, and `Div` do **not** apply affine transforms. |
| Hit Testing | `crates/gpui/src/window.rs:843-853`, `1178-1200`, `5735-5749` | `Hitbox` stores axis-aligned `bounds` and `content_mask` only; `RenderedFrame::hit_test` has no inverse transform. |
| Offscreen Pooling / Blur | `crates/gpui_wgpu/src/wgpu_renderer.rs:1367-1555` | Single-target `main_pass` per frame (`Depth32Float` + surface `frame_view`). `surface_config.usage` is `RENDER_ATTACHMENT` only (no swapchain `COPY_SRC`). No texture pool, separable blur, or backdrop capture. |
| Shadow Blur (Existing) | `crates/gpui/src/scene.rs:782-793`; `shaders.wgsl:1114-1135` | Analytic rounded-rect SDF shadow approximation only (`BoxShadowSpec`). Distinct from subtree content blur (`G4`) and backdrop blur (`G5`). |

---

## 2. Donor Dependency & Disposition Matrix (G1)

| Candidate Capability | Donor Source Reference | Prerequisites & Constraints | Backend Coverage | Chosen Disposition |
|---|---|---|---|---|
| Isolated Offscreen Group (`CompositorLayer`, nested `Scene`, group opacity, blend modes) | GPUI-CE `e31acc48` layer boundaries + Sonora `027d9dbe` layer isolation | Requires nested child `Scene` recursion in `Scene::finish()`, premultiplied-alpha offscreen pipelines (to avoid dark fringes on opaque surfaces), and `viewport_origin` uniform in `GlobalParams` (`shaders.wgsl`). | `gpui_wgpu` (Linux Vulkan, Android Vulkan/GLES, Web WebGL2/WebGPU, Windows wgpu). `gpui_apple` & `gpui_windows` flatten child content cleanly with honest unsupported filter status until native Metal/DX11 shaders are verified. | **Focused port** (`tools/patch_zed_compositor.py`) |
| Bounded GPU Texture Pool (`TexturePool`, bucketed keys, memory cap, LRU reuse) | GPUI-CE `e31acc48` target pool + Sonora `027d9dbe` target reuse | Bucket sizes (64px granularity), explicit `RENDER_ATTACHMENT | TEXTURE_BINDING | COPY_SRC | COPY_DST`, `MAX_POOL_BYTES = 64 MiB`, idle frame eviction, and observable `WgpuCompositorStats`. | `gpui_wgpu` (`WgpuRendererCore`, shared by windowed & `WgpuHeadlessRenderer`). | **Reimplement from the design** |
| Subtree 2D Transform + Inverse Hit Testing (`Window::with_element_transform`, `Hitbox.transform`, `TransformationMatrix::inverse`) | Sonora `027d9dbe` paint transform concept + GPUI-CE hit-test inverse requirement | Composited subtrees render children un-transformed into local offscreen target, then composite textured quad with cumulative 2D affine matrix; `Window::with_element_transform` feeds `Hitbox.transform` during `prepaint`; `RenderedFrame::hit_test` applies `inverse_apply`. | `gpui` (`Window` + `Hitbox` shared across all 6 platforms); GPU affine composite on `gpui_wgpu`; host `HostStateTable` records both local & transformed AABB bounds. | **Reimplement from the design** |
| Subtree Content Blur (`GaussianSeparable` default + `DualKawase` benchmark mode) | Sonora `027d9dbe` Gaussian / Dual-Kawase blur pipelines | WebGL2 lacks storage buffers and dual-source blending (`uses_webgl_instance_data`). Blur passes must use `@group(1)` `UNIFORM` (`CompositorPassParams`, 16-byte aligned 144 bytes) + `@group(2)` `texture_2d` + filtering `sampler`. Dilate offscreen bounds by `3 * radius`. | `gpui_wgpu` (Storage & WebGL2 shaders share identical compositor/blur WGSL entries). | **Focused port** |
| Backdrop Blur (`BackdropBlur`, `BackdropTint`, non-feedback capture) | GPUI-CE `e31acc48` prior-content capture + Sonora `027d9dbe` backdrop filter | Surface textures on WebGL2/Vulkan lack `COPY_SRC`; when `scene.has_backdrop_blur()`, `WgpuRendererCore` routes root pass to a pooled offscreen target, copies underlying pixels *before* compositing the panel (zero self-feedback), runs 0.5x downsampled separable blur, and presents cleanly to `frame_view`. | `gpui_wgpu` (Linux Vulkan, Chrome WebGL2/WebGPU, Android Vulkan/GLES). `gpui_apple` & `gpui_windows` marked `unsupported` until verified on Metal/DX11 runners. | **Reimplement from the design** |
| Wholesale `gpui_render` crate / GPUI-CE branch / fork-level CSS engine | GPUI-CE / Sonora forks | Imports unrelated Scene/layout/backend rewrites incompatible with `v1.30.2` and `gpui_web` constraints. | N/A | **Reject** |

---

## 3. Cross-Platform Honesty & Acceptance Boundary

1. **WebGL2 (`gpui_web` -> `gpui_wgpu`)**: All compositor & blur shaders avoid `var<storage>` and `dual_source_blending`, using 144-byte `Uniform` buffers + `texture_2d<f32>` bindings compatible with WebGL2 downlevel limits.
2. **Backend Capability Truth (`cavetto-motion::RendererCapabilities`)**:
   - `gpui_wgpu` targets (`linux`, `android`, `wasm`) report `supports_compositor_layers = true`, `supports_subtree_transform_2d = true`, `supports_content_blur = true`, `supports_backdrop_blur = true`.
   - `macos`, `ios`, `windows` continue compiling cleanly (flattening nested `CompositorLayer.content` passes without crashing) while honestly reporting `supports_content_blur = false` / `supports_backdrop_blur = false` / `supports_subtree_transform_2d = false` until Metal (`gpui_apple`) & DirectX 11 (`gpui_windows`) shader implementations are verified on hardware runners (`G6`).
