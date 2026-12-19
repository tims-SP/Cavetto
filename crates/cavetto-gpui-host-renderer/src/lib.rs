//! Spec: docs/specs/scene-and-host.md, docs/specs/gpui-backend.md, docs/product/features/FTR-TST-009-visual-regression-testing.md (CON-HOST-EVENT-BRIDGE, CON-GPUI-HOST-RENDERER, CON-GPUI-COMPOSITOR, CTR-HOST-CONTRACT-0.1, CTR-GCP-EVENT-0.1)
mod drag;
mod text_input;
mod viewport;
#[cfg(not(target_family = "wasm"))]
pub mod backend;
pub mod host_state;
pub mod render_target;
pub mod renderer;
#[cfg(all(not(target_family = "wasm"), feature = "headless-capture"))]
pub mod headless_capture;

#[cfg(not(target_family = "wasm"))]
pub use backend::{GpuiUiBackend, RootHostView};
// HeadlessTestWindow 仅在 headless-capture feature 下存在；backend 模块本身非 wasm。
#[cfg(all(not(target_family = "wasm"), feature = "headless-capture"))]
pub use backend::HeadlessTestWindow;
pub use host_state::{
    FrameCaptureBackend,
    HostStateTable,
    InputHostState,
    LinuxXvfbCapture,
    NativeFrameCapture,
    NodeHostEntry,
    hit_test_nodes_with_transforms,
};
pub use render_target::{
    MAX_RENDER_TARGET_DIMENSION, MAX_RENDER_TARGET_PIXELS, RenderPixelFormat, RenderTarget,
    RenderTargetDescriptor, RenderTargetError, RenderTargetRegion, TextureAddressMode,
    TextureFilter, TextureSampler,
};
pub use renderer::{EventDispatcherFn, render_scene_tree};
#[cfg(all(not(target_family = "wasm"), feature = "headless-capture"))]
pub use headless_capture::{
    detect_gpu_renderer_name,
    encode_rgba_to_png,
    render_scene_to_png,
    render_scene_to_render_target,
    render_scene_to_rgba,
};
