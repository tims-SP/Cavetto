//! Spec: docs/specs/rune-backend.md. Native window ownership and wake-up.
//! The JS owner can publish or answer tooling without synchronously waiting
//! for the UI thread. Never run JS or a blocking receive in a Rune callback.
use super::{capture, frame_drawn, view, RuneView, SharedHost};
use async_channel::Receiver;
use cavetto_scene_mutation::ui_backend::{
    UiBackendHost, UiBackendIdentity, UiEventSink, UiInputJob, UiMotionCommand, UiWindowSpec,
};
use cavetto_scene_mutation::Scene;
use futures_lite::future::{block_on, or};
use parking_lot::Mutex;
use rune::{AppHandle, AppSpec};
use std::sync::Arc;

mod commands;
mod inject;
#[cfg(any(target_os = "android", test))]
mod window_start;
#[cfg(target_os = "android")]
pub(super) type WindowStart = window_start::WindowStart<Arc<dyn UiEventSink>>;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod shortcut;
pub(super) use inject::{confirm_drawn_input, Pending};

#[cfg(target_os = "android")]
pub(super) struct WakeLease(Receiver<()>);

#[cfg(target_os = "android")]
impl Drop for WakeLease {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// One engine instance per window. Cloned handles are weakly scoped to the
/// running window, so closing a window also retires its capture endpoint.
pub struct RuneUiBackend {
    application_id: Option<&'static str>,
    window: Mutex<Option<AppHandle<RuneView>>>,
}

// The manager worker can prepare a signed name before the desktop window starts.
// Share one embedded fallback without replacing Rune's primary text families.
#[cfg(target_os = "linux")]
impl RuneUiBackend {
    pub fn register_han_fallback() {
        static REGISTER: std::sync::Once = std::sync::Once::new();
        REGISTER.call_once(|| {
            let _ = rune::text::add_static_font(include_bytes!(
                "../../../assets/fonts/CavettoHan-Regular.otf"
            ));
        });
    }
}

impl Default for RuneUiBackend {
    fn default() -> Self {
        // Start system fallback discovery alongside VM and workspace boot.
        // This is asynchronous. Use prewarm_label on a worker before
        // publishing identity text that must be readable on first paint.
        rune::text::prewarm_system_fonts();
        Self {
            application_id: None,
            window: Mutex::new(None),
        }
    }
}

impl RuneUiBackend {
    /// Resolve font fallbacks for a short, known label before it
    /// becomes actionable. Run on the producer thread, never in a paint
    /// callback or under the host state lock. Rune's thread-local measurer
    /// loads missing families synchronously into the shared font cache,
    /// while live windows deliberately draw through a cache miss.
    pub fn prewarm_label(label: &str, size_px: u32, weight: u16) {
        if !label.is_ascii() {
            #[cfg(target_os = "linux")]
            Self::register_han_fallback();
            let style = rune::TextStyle::new(size_px as f32, f32::from(weight));
            let _ = rune::text::measure(label, &[], style, None);
        }
    }

    /// Use the platform default application id for development.
    pub fn new() -> Self {
        Self::default()
    }

    /// Use the id from the installed desktop entry for window grouping.
    pub fn for_application(id: &'static str) -> Self {
        let backend = Self::default();
        #[cfg(target_os = "linux")]
        Self::register_han_fallback();
        Self {
            application_id: Some(id),
            ..backend
        }
    }
}

enum Work {
    Published,
    Input(UiInputJob),
    Motion(UiMotionCommand),
    Closed,
}

async fn next<T>(rx: &Option<Receiver<T>>) -> T {
    if let Some(channel) = rx {
        if let Ok(job) = channel.recv().await {
            return job;
        }
    }
    std::future::pending().await
}

fn forward(
    window: AppHandle<RuneView>,
    wake: Receiver<()>,
    input: Option<Receiver<UiInputJob>>,
    motion: Option<Receiver<UiMotionCommand>>,
) {
    block_on(async {
        loop {
            let work = or(
                async { wake.recv().await.map_or(Work::Closed, |()| Work::Published) },
                or(async { Work::Input(next(&input).await) }, async {
                    Work::Motion(next(&motion).await)
                }),
            )
            .await;
            match work {
                Work::Closed => {
                    window.close();
                    return;
                }
                Work::Published => window.update_if(|view, tx| {
                    tx.instant();
                    view.refresh_with_focus(false, tx)
                }),
                Work::Input(job) => window.update_if(move |view, tx| {
                    inject::request(view, tx, job);
                    false
                }),
                Work::Motion(cmd) => window.update_if(move |view, tx| {
                    let changed = commands::handle(view, cmd, tx);
                    if changed {
                        // The Scene already contains this tick's sampled values.
                        // Interpolating a second time would lag the Motion clock.
                        tx.instant();
                    }
                    changed
                }),
            }
        }
    });
}

impl UiBackendHost for RuneUiBackend {
    #[cfg(target_os = "ios")]
    fn has_ios_presenter(&self) -> bool { true }

    #[cfg(target_os = "ios")]
    fn request_ios_presenter(&self, generation:u64, revision:u64,
        live:Arc<dyn Fn()->bool+Send+Sync>, cancel:Arc<dyn Fn()+Send+Sync>,
        action:Box<dyn FnOnce(Result<*mut std::ffi::c_void,String>)+Send>) -> Result<(),String> {
        let window=self.window.lock().clone().ok_or("no live iOS Rune window")?;
        window.update_if(move |view,_| {
            if view.generation!=generation || view.scene.revision()!=revision {
                action(Err("retired iOS window publication".into()));
            } else {view.ios_anchor.with_presenter(live,cancel,action);}
            false
        });
        Ok(())
    }

    fn identity(&self) -> UiBackendIdentity {
        UiBackendIdentity {
            backend_id: "rune".into(),
            implementation: "anomalyco/rune@dbc123fea7ed079d32b496bfdcfea5623bf8735a".into(),
            backend_label: "Rune".into(),
            supports_offscreen_capture: true,
            supports_window_loop: true,
            platform_os: std::env::consts::OS.into(),
        }
    }

    fn gpu_renderer_name(&self) -> String {
        self.window
            .lock()
            .as_ref()
            .and_then(AppHandle::gpu_adapter_info)
            .map_or_else(|| "unknown".into(), |info| info.name)
    }

    fn render_capture_renderer_name(&self) -> String {
        // capture::render constructs a separate CPU Runtime. The adapter
        // backing the native window is relevant only to frame readback.
        "rune-cpu-offscreen".to_owned()
    }

    fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
        let window = self.window.lock().clone().ok_or("no live Rune window")?;
        capture::window(&window)
    }

    fn capture_render_png(
        &self,
        scene: &Scene,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Result<Vec<u8>, String> {
        capture::render(scene, width, height, scale)
    }

    fn run_window(
        &self,
        spec: UiWindowSpec,
        shared: SharedHost,
        sink: Arc<dyn UiEventSink>,
        wake: Receiver<()>,
    ) -> Result<(), String> {
        let size = (spec.width_px, spec.height_px);
        if [size.0, size.1]
            .iter()
            .any(|n| !n.is_finite() || *n <= 0. || *n > 16384.)
        {
            return Err("invalid window dimensions".into());
        }
        // Fast process exit would skip VM shutdown, pending store writes,
        // trial confirmation, and the installation lease destructors.
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        rune::orderly_exit();
        #[cfg(target_os = "android")]
        let startup = Arc::new(WindowStart::new(Arc::clone(&sink)));
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        let focus = {
            let generation = shared.0.lock().generation;
            sink.window_focus_handler(generation)
        };
        let state = RuneView::new(shared.clone(), sink);
        #[cfg(target_os = "android")]
        let state = RuneView {
            _wake_lease: Some(WakeLease(wake.clone())),
            window_start: std::cell::Cell::new(Some(Arc::clone(&startup))),
            ..state
        };
        let mut options = AppSpec::without_init(spec.title, size, view);
        // Preserve explicitly requested compact viewports. Rune's default
        // 420-point minimum otherwise silently widens the 320-point layout.
        options.min_size = Some((size.0.min(320.), size.1.min(400.)));
        options.setup = Some(RuneView::setup);
        options.poll = Some(|view, _, tx| {
            // The native window must finish routing injected keys before refreshing the Scene.
            inject::poll(view, tx)
        });
        let mut app = state
            .application(options)
            .args([])
            .on_frame_drawn(frame_drawn);
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        {
            app = app.on_key_capture(shortcut::capture);
            if let Some(report) = focus {
                app = app.on_window_focus(move |event| report(event.focused(), event.at()));
            }
        }
        if let Some(id) = self.application_id {
            app = app.app_id(id);
        }
        let handle = app.handle();
        {
            let mut active = self.window.lock();
            if active.is_some() {
                return Err("Rune window already running".into());
            }
            *active = Some(handle.clone());
        }
        let (input, motion) = {
            let mut state = shared.0.lock();
            (state.host_input_rx.take(), state.motion_rx.take())
        };
        let channel = wake.clone();
        let thread = std::thread::Builder::new()
            .name("cavetto-ui-wake".into())
            .spawn(move || forward(handle, channel, input, motion));
        let result = match thread {
            Ok(waker) => {
                let result = app.try_run();
                #[cfg(target_os = "android")]
                {
                    if result.is_ok() {
                        // RuneActivity owns the view and WakeLease from now on.
                        drop(waker);
                        return Ok(());
                    }
                    // The failed registration only owns this App's wake
                    // channel. Let its forwarder exit without joining on UI.
                    wake.close();
                    drop(waker);
                    result
                }
                #[cfg(not(target_os = "android"))]
                {
                    wake.close();
                    result.and(
                        waker
                            .join()
                            .map_err(|_| "UI wake thread stopped".to_string()),
                    )
                }
            }
            Err(err) => Err(format!("cannot start UI wake thread: {err}")),
        };
        self.window.lock().take();
        #[cfg(target_os = "android")]
        if let Err(error) = &result {
            startup.finish(|sink| sink.window_start_finished(Err(error.clone())));
        }
        result
    }
}
