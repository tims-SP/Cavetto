//! Spec: docs/product/features/FTR-TST-009-visual-regression-testing.md (CON-VISUAL-TESTING, CON-GPUI-HOST-RENDERER)
//! DT3 (`FTR-TST-009`): Headless Offscreen GPUI Render & Readback Helpers.
//! Renders a committed `cavetto_scene_mutation::Scene` through the real `render_scene_tree`
//! pipeline and `gpui_wgpu::WgpuHeadlessRenderer` without touching host window management.

use crate::host_state::HostStateTable;
use crate::render_target::{
    RenderTarget, RenderTargetDescriptor, RenderTargetError,
};
use crate::renderer::{render_scene_tree, EventDispatcherFn};
use cavetto_scene_mutation::Scene;
use gpui::{
    px, size, AppContext, Context, HeadlessAppContext, IntoElement, Render, Window,
};
use gpui_wgpu::{CosmicTextSystem, WgpuHeadlessRenderer};
use image::{DynamicImage, ImageFormat, RgbaImage};
use std::cell::RefCell;
use std::io::Cursor;
use std::rc::Rc;
use std::sync::Arc;

struct OffscreenSceneView {
    scene: Scene,
    host_state: Rc<RefCell<HostStateTable>>,
    dispatcher: EventDispatcherFn,
}

impl Render for OffscreenSceneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render_scene_tree(
            &self.scene,
            self.host_state.clone(),
            "offscreen-render".to_string(),
            self.dispatcher.clone(),
            window,
            cx,
        )
    }
}

/// Label from the first headless probe in this process. A platform query
/// must not create another GPU device or recompile shaders on each call.
/// Actual captures still report their own initialization and rendering errors.
pub fn detect_gpu_renderer_name() -> String {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| match WgpuHeadlessRenderer::new() {
        Ok(_) => format!("{}-wgpu-headless", std::env::consts::OS),
        Err(_) => format!("{}-host", std::env::consts::OS),
    }).clone()
}

/// Renders a committed `Scene` offscreen via `HeadlessAppContext` + `WgpuHeadlessRenderer`
/// and returns the raw RGBA8 pixels (`RgbaImage`).
pub fn render_scene_to_rgba(
    scene: &Scene,
    width: u32,
    height: u32,
    scale_factor: f32,
) -> Result<RgbaImage, String> {
    let width = width.max(1);
    let height = height.max(1);
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };

    let text_system = Arc::new(CosmicTextSystem::new("fallback"));
    let mut app_cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
        Ok(Some(Box::new(WgpuHeadlessRenderer::new()?)))
    });

    let scene_clone = scene.clone();
    let host_state = Rc::new(RefCell::new(HostStateTable::new()));
    let dispatcher: EventDispatcherFn = Rc::new(|_| {});

    let handle = app_cx
        .open_window(size(px(width as f32), px(height as f32)), move |_, cx| {
            cx.new(|_| OffscreenSceneView {
                scene: scene_clone,
                host_state,
                dispatcher,
            })
        })
        .map_err(|e| format!("headless open_window failed: {e}"))?;

    app_cx.simulate_window_scale_factor_change(handle.into(), scale);
    app_cx.run_until_parked();

    let img = app_cx
        .capture_screenshot(handle.into())
        .map_err(|e| format!("headless capture_screenshot failed: {e}"))?;
    Ok(img)
}

/// Encodes an `RgbaImage` as lossless PNG bytes.
pub fn encode_rgba_to_png(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .map_err(|e| format!("encode PNG failed: {e}"))?;
    Ok(out)
}

/// Renders a committed `Scene` offscreen into an owned reusable [`RenderTarget`].
///
/// The descriptor is validated before GPU work starts, and its pixel format
/// must match the headless RGBA8 readback (both sRGB and linear RGBA8 store
/// the same byte layout).
pub fn render_scene_to_render_target(
    scene: &Scene,
    descriptor: RenderTargetDescriptor,
) -> Result<RenderTarget, RenderTargetError> {
    descriptor.validate()?;
    let rgba = render_scene_to_rgba(
        scene,
        descriptor.width(),
        descriptor.height(),
        descriptor.scale_factor(),
    )
    .map_err(RenderTargetError::Render)?;
    RenderTarget::from_rgba8(descriptor, rgba.into_raw())
}

/// Renders a committed `Scene` offscreen directly to encoded PNG bytes.
pub fn render_scene_to_png(
    scene: &Scene,
    width: u32,
    height: u32,
    scale_factor: f32,
) -> Result<Vec<u8>, String> {
    let img = render_scene_to_rgba(scene, width, height, scale_factor)?;
    encode_rgba_to_png(&img)
}
