use super::display::AndroidDisplay;
use android_activity::{AndroidApp, AndroidAppWaker};
use futures::channel::oneshot;
use gpui::{
    AnyWindowHandle, Bounds, Capslock, DevicePixels, DispatchEventResult, FrameRequestSource,
    GpuSpecs, HeadlessAtlas, Modifiers, Pixels, PlatformAtlas, PlatformDisplay, PlatformInput,
    PlatformInputHandler, PlatformWindow, Point, PromptButton, PromptLevel, RequestFrameOptions,
    Scene, Size, WindowAppearance, WindowBackgroundAppearance, WindowBounds, WindowControlArea,
    WindowInsets, WindowParams, WindowVisibility, px, size,
};
use gpui_wgpu::{GpuContext, WgpuRenderer, WgpuSurfaceConfig, wgpu};
use ndk::native_window::NativeWindow;
use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, DisplayHandle, HasDisplayHandle, HasWindowHandle,
    RawDisplayHandle, RawWindowHandle, WindowHandle,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Debug)]
struct AndroidNativeWindowHandle {
    window: NativeWindow,
}

// SAFETY: NativeWindow 持有的 ANativeWindow 引用计数由 NDK 原子 acquire/release 管理；
// 本包装仅在有效引用持有期间共享读取窗口指针，窗口销毁由平台层串行执行。
unsafe impl Send for AndroidNativeWindowHandle {}
// SAFETY: 共享引用只读取窗口指针用于创建 raw window handle，不暴露可变别名；底层引用计数线程安全。
unsafe impl Sync for AndroidNativeWindowHandle {}

impl HasWindowHandle for AndroidNativeWindowHandle {
    fn window_handle(&self) -> Result<WindowHandle<'_>, raw_window_handle::HandleError> {
        let ptr = self.window.ptr().cast::<std::ffi::c_void>();
        let handle = AndroidNdkWindowHandle::new(ptr);
        // SAFETY: `self.window` retains the underlying `ANativeWindow` via NDK refcounting.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::AndroidNdk(handle)) })
    }
}

impl HasDisplayHandle for AndroidNativeWindowHandle {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, raw_window_handle::HandleError> {
        let handle = AndroidDisplayHandle::new();
        // SAFETY: Android display handle carries no pointer lifetime.
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Android(handle)) })
    }
}

#[derive(Default)]
pub(crate) struct WindowCallbacks {
    pub(crate) request_frame: Option<Box<dyn FnMut(RequestFrameOptions)>>,
    pub(crate) input: Option<Box<dyn FnMut(PlatformInput) -> DispatchEventResult>>,
    pub(crate) active_status_change: Option<Box<dyn FnMut(bool)>>,
    pub(crate) visibility_change: Option<Box<dyn FnMut(WindowVisibility)>>,
    pub(crate) hover_status_change: Option<Box<dyn FnMut(bool)>>,
    pub(crate) resize: Option<Box<dyn FnMut(Size<Pixels>, f32)>>,
    pub(crate) moved: Option<Box<dyn FnMut()>>,
    pub(crate) display_changed: Option<Box<dyn FnMut()>>,
    pub(crate) should_close: Option<Box<dyn FnMut() -> bool>>,
    pub(crate) hit_test_window_control: Option<Box<dyn FnMut() -> Option<WindowControlArea>>>,
    pub(crate) close: Option<Box<dyn FnOnce()>>,
    pub(crate) appearance_changed: Option<Box<dyn FnMut()>>,
    pub(crate) insets_changed: Option<Box<dyn FnMut(WindowInsets)>>,
    pub(crate) back_handler: Option<Box<dyn FnMut()>>,
}

pub(crate) struct AndroidWindowState {
    pub(crate) app: AndroidApp,
    pub(crate) waker: AndroidAppWaker,
    pub(crate) gpu_context: GpuContext,
    pub(crate) renderer: RefCell<Option<WgpuRenderer>>,
    pub(crate) fallback_atlas: Arc<dyn PlatformAtlas>,
    pub(crate) native_window: RefCell<Option<NativeWindow>>,
    pub(crate) size_px: Cell<(i32, i32)>,
    pub(crate) scale_factor: Cell<f32>,
    pub(crate) visibility: Cell<WindowVisibility>,
    pub(crate) active: Cell<bool>,
    pub(crate) frame_pending: Cell<bool>,
    pub(crate) back_enabled: Cell<bool>,
    pub(crate) mouse_position: Cell<Point<Pixels>>,
    pub(crate) title: RefCell<String>,
    pub(crate) input_handler: RefCell<Option<PlatformInputHandler>>,
    pub(crate) callbacks: RefCell<WindowCallbacks>,
}

pub struct AndroidWindow(pub(crate) Rc<AndroidWindowState>);

impl AndroidWindow {
    pub(crate) fn new(
        _handle: AnyWindowHandle,
        params: WindowParams,
        app: AndroidApp,
        waker: AndroidAppWaker,
        gpu_context: GpuContext,
    ) -> anyhow::Result<Self> {
        let density = app.config().density().unwrap_or(420) as f32;
        let scale_factor = (density / 160.0).max(1.0);
        let initial_nw = app.native_window();
        let (width_px, height_px) = if let Some(ref nw) = initial_nw {
            (nw.width().max(1), nw.height().max(1))
        } else {
            (
                ((f32::from(params.bounds.size.width) * scale_factor).round() as i32).max(1),
                ((f32::from(params.bounds.size.height) * scale_factor).round() as i32).max(1),
            )
        };

        let state = Rc::new(AndroidWindowState {
            app,
            waker,
            gpu_context,
            renderer: RefCell::new(None),
            fallback_atlas: Arc::new(HeadlessAtlas::default()),
            native_window: RefCell::new(None),
            size_px: Cell::new((width_px, height_px)),
            scale_factor: Cell::new(scale_factor),
            visibility: Cell::new(if initial_nw.is_some() {
                WindowVisibility::Visible
            } else {
                WindowVisibility::Hidden
            }),
            active: Cell::new(true),
            frame_pending: Cell::new(true),
            back_enabled: Cell::new(false),
            mouse_position: Cell::new(Point::default()),
            title: RefCell::new("cavetto-android".to_string()),
            input_handler: RefCell::new(None),
            callbacks: RefCell::new(WindowCallbacks::default()),
        });

        if let Some(nw) = initial_nw {
            state.attach_native_window(nw)?;
        }

        Ok(Self(state))
    }

    pub(crate) fn state(&self) -> Rc<AndroidWindowState> {
        Rc::clone(&self.0)
    }
}

impl AndroidWindowState {
    fn create_renderer_for_window(
        &self,
        handle: &AndroidNativeWindowHandle,
        config: WgpuSurfaceConfig,
    ) -> anyhow::Result<WgpuRenderer> {
        let force_gles = std::env::var_os("GPUI_ANDROID_FORCE_GLES").is_some();
        if !force_gles {
            let vk_cfg = WgpuSurfaceConfig {
                size: config.size,
                transparent: config.transparent,
                preferred_present_mode: config.preferred_present_mode,
            };
            match WgpuRenderer::new_with_backends(
                Rc::clone(&self.gpu_context),
                handle,
                vk_cfg,
                None,
                wgpu::Backends::VULKAN,
            ) {
                Ok(renderer) => {
                    log::info!("cavetto_gpui_android: initialized WgpuRenderer on Vulkan");
                    return Ok(renderer);
                }
                Err(err) => {
                    log::warn!(
                        "cavetto_gpui_android: Vulkan surface/adapter unavailable ({err:#}); falling back to GLES"
                    );
                    *self.gpu_context.borrow_mut() = None;
                }
            }
        }
        let gl_renderer = WgpuRenderer::new_with_backends(
            Rc::clone(&self.gpu_context),
            handle,
            config,
            None,
            wgpu::Backends::GL,
        )?;
        log::info!("cavetto_gpui_android: initialized WgpuRenderer on GLES");
        Ok(gl_renderer)
    }

    pub(crate) fn attach_native_window(&self, nw: NativeWindow) -> anyhow::Result<()> {
        let width_px = nw.width().max(1);
        let height_px = nw.height().max(1);
        let raw_density = self.app.config().density();
        let density = raw_density.unwrap_or(420) as f32;
        let scale = (density / 160.0).max(1.0);
        log::info!(
            "cavetto_gpui_android: attach_native_window size={width_px}x{height_px} raw_density={raw_density:?} scale={scale}"
        );
        self.size_px.set((width_px, height_px));
        self.scale_factor.set(scale);

        let handle = AndroidNativeWindowHandle { window: nw.clone() };
        let config = WgpuSurfaceConfig {
            size: Size {
                width: DevicePixels(width_px),
                height: DevicePixels(height_px),
            },
            transparent: false,
            preferred_present_mode: Some(wgpu::PresentMode::Fifo),
        };

        let mut needs_recreate = false;
        {
            let mut renderer_slot = self.renderer.borrow_mut();
            if let Some(ref mut renderer) = *renderer_slot {
                let instance = self
                    .gpu_context
                    .borrow()
                    .as_ref()
                    .map(|c| c.instance.clone());
                if let Some(ref inst) = instance {
                    if let Err(err) = renderer.replace_surface(&handle, config, inst) {
                        log::warn!("cavetto_gpui_android: replace_surface failed ({err:#}), recreating renderer");
                        needs_recreate = true;
                    } else {
                        renderer.update_drawable_size(Size {
                            width: DevicePixels(width_px),
                            height: DevicePixels(height_px),
                        });
                    }
                }
            } else {
                let fresh = self.create_renderer_for_window(&handle, config)?;
                *renderer_slot = Some(fresh);
            }
        }
        if needs_recreate {
            *self.renderer.borrow_mut() = None;
            let fresh = self.create_renderer_for_window(
                &handle,
                WgpuSurfaceConfig {
                    size: Size {
                        width: DevicePixels(width_px),
                        height: DevicePixels(height_px),
                    },
                    transparent: false,
                    preferred_present_mode: Some(wgpu::PresentMode::Fifo),
                },
            )?;
            *self.renderer.borrow_mut() = Some(fresh);
        }

        *self.native_window.borrow_mut() = Some(nw);
        let prev_vis = self.visibility.replace(WindowVisibility::Visible);
        if prev_vis != WindowVisibility::Visible {
            let cb = self.callbacks.borrow_mut().visibility_change.take();
            if let Some(mut cb) = cb {
                cb(WindowVisibility::Visible);
                let mut cbs = self.callbacks.borrow_mut();
                if cbs.visibility_change.is_none() {
                    cbs.visibility_change = Some(cb);
                }
            }
        }
        self.frame_pending.set(true);
        self.waker.wake();
        Ok(())
    }

    pub(crate) fn detach_native_window(&self) {
        if let Some(ref mut renderer) = *self.renderer.borrow_mut() {
            renderer.unconfigure_surface();
        }
        *self.native_window.borrow_mut() = None;
        let prev_vis = self.visibility.replace(WindowVisibility::Hidden);
        if prev_vis != WindowVisibility::Hidden {
            let cb = self.callbacks.borrow_mut().visibility_change.take();
            if let Some(mut cb) = cb {
                cb(WindowVisibility::Hidden);
                let mut cbs = self.callbacks.borrow_mut();
                if cbs.visibility_change.is_none() {
                    cbs.visibility_change = Some(cb);
                }
            }
        }
    }

    pub(crate) fn handle_resize(&self) {
        let (width_px, height_px) = if let Some(ref nw) = *self.native_window.borrow() {
            (nw.width().max(1), nw.height().max(1))
        } else {
            self.size_px.get()
        };
        let density = self.app.config().density().unwrap_or(420) as f32;
        let scale = (density / 160.0).max(1.0);
        self.size_px.set((width_px, height_px));
        self.scale_factor.set(scale);

        if let Some(ref mut renderer) = *self.renderer.borrow_mut() {
            renderer.update_drawable_size(Size {
                width: DevicePixels(width_px),
                height: DevicePixels(height_px),
            });
        }
        let logical = size(
            px((width_px as f32) / scale),
            px((height_px as f32) / scale),
        );
        let cb = self.callbacks.borrow_mut().resize.take();
        if let Some(mut cb) = cb {
            cb(logical, scale);
            let mut cbs = self.callbacks.borrow_mut();
            if cbs.resize.is_none() {
                cbs.resize = Some(cb);
            }
        }
        self.frame_pending.set(true);
        self.waker.wake();
    }

    pub(crate) fn notify_active(&self, active: bool) {
        let prev = self.active.replace(active);
        if prev != active {
            let cb = self.callbacks.borrow_mut().active_status_change.take();
            if let Some(mut cb) = cb {
                cb(active);
                let mut cbs = self.callbacks.borrow_mut();
                if cbs.active_status_change.is_none() {
                    cbs.active_status_change = Some(cb);
                }
            }
        }
    }

    pub(crate) fn dispatch_input(&self, input: PlatformInput) -> DispatchEventResult {
        if let PlatformInput::Touch(ref touch) = input {
            self.mouse_position.set(touch.position);
        }
        let cb = self.callbacks.borrow_mut().input.take();
        let res = if let Some(mut cb) = cb {
            let r = cb(input);
            let mut cbs = self.callbacks.borrow_mut();
            if cbs.input.is_none() {
                cbs.input = Some(cb);
            }
            r
        } else {
            DispatchEventResult::default()
        };
        self.frame_pending.set(true);
        self.waker.wake();
        res
    }

    pub(crate) fn trigger_back_if_enabled(&self) -> bool {
        if !self.back_enabled.get() {
            return false;
        }
        let cb = self.callbacks.borrow_mut().back_handler.take();
        if let Some(mut cb) = cb {
            cb();
            let mut cbs = self.callbacks.borrow_mut();
            if cbs.back_handler.is_none() {
                cbs.back_handler = Some(cb);
            }
            return true;
        }
        false
    }

    pub(crate) fn service_frame(&self) {
        if !self.frame_pending.get() || self.visibility.get() != WindowVisibility::Visible {
            return;
        }
        self.frame_pending.set(false);
        let cb = self.callbacks.borrow_mut().request_frame.take();
        if let Some(mut cb) = cb {
            cb(RequestFrameOptions {
                require_presentation: false,
                force_render: false,
                signal_at: None,
                signal_source: FrameRequestSource::LocalSchedule,
            });
            let mut cbs = self.callbacks.borrow_mut();
            if cbs.request_frame.is_none() {
                cbs.request_frame = Some(cb);
            }
        }
    }
}

impl HasWindowHandle for AndroidWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, raw_window_handle::HandleError> {
        let ptr = self
            .0
            .native_window
            .borrow()
            .as_ref()
            .map(|nw| nw.ptr().cast::<std::ffi::c_void>())
            .ok_or(raw_window_handle::HandleError::Unavailable)?;
        let handle = AndroidNdkWindowHandle::new(ptr);
        // SAFETY: Pointer comes from an active `NativeWindow` owned by `self.0`.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::AndroidNdk(handle)) })
    }
}

impl HasDisplayHandle for AndroidWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, raw_window_handle::HandleError> {
        let handle = AndroidDisplayHandle::new();
        // SAFETY: Android display handle carries no pointer lifetime.
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Android(handle)) })
    }
}

impl PlatformWindow for AndroidWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        let (w, h) = self.0.size_px.get();
        let scale = self.0.scale_factor.get();
        Bounds {
            origin: Point::default(),
            size: size(px((w as f32) / scale), px((h as f32) / scale)),
        }
    }

    fn is_maximized(&self) -> bool {
        true
    }

    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Fullscreen(self.bounds())
    }

    fn content_size(&self) -> Size<Pixels> {
        self.bounds().size
    }

    fn resize(&mut self, _size: Size<Pixels>) {}

    fn scale_factor(&self) -> f32 {
        self.0.scale_factor.get()
    }

    fn appearance(&self) -> WindowAppearance {
        WindowAppearance::Dark
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        let (w, h) = self.0.size_px.get();
        Some(Rc::new(AndroidDisplay::new(w, h, self.0.scale_factor.get())))
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.0.mouse_position.get()
    }

    fn modifiers(&self) -> Modifiers {
        Modifiers::default()
    }

    fn capslock(&self) -> Capslock {
        Capslock::default()
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        *self.0.input_handler.borrow_mut() = Some(input_handler);
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.0.input_handler.borrow_mut().take()
    }

    fn prompt(
        &self,
        _level: PromptLevel,
        _msg: &str,
        _detail: Option<&str>,
        _answers: &[PromptButton],
    ) -> Option<oneshot::Receiver<usize>> {
        None
    }

    fn activate(&self) {
        self.0.notify_active(true);
    }

    fn is_active(&self) -> bool {
        self.0.active.get()
    }

    fn visibility(&self) -> WindowVisibility {
        self.0.visibility.get()
    }

    fn is_hovered(&self) -> bool {
        false
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Opaque
    }

    fn set_title(&mut self, title: &str) {
        *self.0.title.borrow_mut() = title.to_string();
    }

    fn get_title(&self) -> String {
        self.0.title.borrow().clone()
    }

    fn set_background_appearance(&self, _background_appearance: WindowBackgroundAppearance) {}

    fn minimize(&self) {}

    fn zoom(&self) {}

    fn toggle_fullscreen(&self) {}

    fn is_fullscreen(&self) -> bool {
        true
    }

    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        self.0.callbacks.borrow_mut().request_frame = Some(callback);
    }

    fn on_input(&self, callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        self.0.callbacks.borrow_mut().input = Some(callback);
    }

    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.0.callbacks.borrow_mut().active_status_change = Some(callback);
    }

    fn on_visibility_change(&self, callback: Box<dyn FnMut(WindowVisibility)>) {
        self.0.callbacks.borrow_mut().visibility_change = Some(callback);
    }

    fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.0.callbacks.borrow_mut().hover_status_change = Some(callback);
    }

    fn on_resize(&self, callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        self.0.callbacks.borrow_mut().resize = Some(callback);
    }

    fn on_moved(&self, callback: Box<dyn FnMut()>) {
        self.0.callbacks.borrow_mut().moved = Some(callback);
    }

    fn on_display_changed(&self, callback: Box<dyn FnMut()>) {
        self.0.callbacks.borrow_mut().display_changed = Some(callback);
    }

    fn on_should_close(&self, callback: Box<dyn FnMut() -> bool>) {
        self.0.callbacks.borrow_mut().should_close = Some(callback);
    }

    fn on_hit_test_window_control(&self, callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
        self.0.callbacks.borrow_mut().hit_test_window_control = Some(callback);
    }

    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        self.0.callbacks.borrow_mut().close = Some(callback);
    }

    fn on_appearance_changed(&self, callback: Box<dyn FnMut()>) {
        self.0.callbacks.borrow_mut().appearance_changed = Some(callback);
    }

    fn draw(&self, scene: &Scene) {
        if let Some(ref mut renderer) = *self.0.renderer.borrow_mut() {
            let ok = renderer.draw(scene);
            log::info!(
                "cavetto_gpui_android: draw ok={ok} quads={} shadows={} sprites={}",
                scene.quads.len(),
                scene.shadows.len(),
                scene.monochrome_sprites.len() + scene.polychrome_sprites.len()
            );
            if !ok {
                self.0.frame_pending.set(true);
                self.0.waker.wake();
            }
        }
    }

    fn schedule_frame(&self) {
        self.0.frame_pending.set(true);
        self.0.waker.wake();
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        if let Some(ref renderer) = *self.0.renderer.borrow() {
            return renderer.sprite_atlas().clone() as Arc<dyn PlatformAtlas>;
        }
        Arc::clone(&self.0.fallback_atlas)
    }

    fn is_subpixel_rendering_supported(&self) -> bool {
        false
    }

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.0
            .renderer
            .borrow()
            .as_ref()
            .and_then(|r| r.gpu_specs())
    }

    fn update_ime_position(&self, _bounds: Bounds<Pixels>) {}

    fn on_insets_changed(&self, callback: Box<dyn FnMut(WindowInsets)>) {
        self.0.callbacks.borrow_mut().insets_changed = Some(callback);
    }

    fn set_back_handler(&self, callback: Box<dyn FnMut()>) {
        self.0.callbacks.borrow_mut().back_handler = Some(callback);
    }

    fn set_back_enabled(&self, enabled: bool) {
        self.0.back_enabled.set(enabled);
    }

    fn show_soft_keyboard(&self) {
        self.0.app.show_soft_input(true);
    }

    fn hide_soft_keyboard(&self) {
        self.0.app.hide_soft_input(true);
    }
}
