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
    #[cfg(target_os = "linux")]
    review_fonts: bool,
    window: Mutex<Option<AppHandle<RuneView>>>,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelCoverage {
    Default,
    Installed(&'static str),
    Unresolved,
}

// The manager worker can prepare a signed name before the desktop window starts.
// Share one embedded fallback without replacing Rune's primary text families.
#[cfg(target_os = "linux")]
impl RuneUiBackend {
    /// Check a short identity label on the manager worker before publication.
    pub fn review_label(label: &str, size_px: u32, weight: u16) -> LabelCoverage {
        use rune::text::{self, MeasuredLayout, SpanStyle};
        use std::cell::RefCell;

        type Entry = (String, u32, u16, LabelCoverage);
        std::thread_local! {
            static CACHE: RefCell<Option<Entry>> = const { RefCell::new(None) };
        }

        fn complete(layout: &MeasuredLayout) -> bool {
            let mut seen = false;
            for run in layout.glyph_runs() {
                for glyph in run.glyphs() {
                    if glyph.id == 0 {
                        return false;
                    }
                    seen = true;
                }
            }
            seen
        }

        if label.is_ascii() {
            return LabelCoverage::Default;
        }
        if label.chars().take(81).count() > 80 {
            return LabelCoverage::Unresolved;
        }
        Self::prewarm_label(label, size_px, weight);
        let style = || rune::TextStyle::new(size_px as f32, f32::from(weight));
        if complete(&text::layout(label, &[], style(), None)) {
            return LabelCoverage::Default;
        }
        if !text::system_fonts_enabled() {
            return LabelCoverage::Unresolved;
        }

        let renders = |name: &str| {
            let span = SpanStyle::new(0, label.len()).family(name);
            complete(&text::layout_styled(
                label,
                &[],
                &[span],
                style(),
                None,
                Default::default(),
            ))
        };
        // Only the current review can be rebuilt by the manager worker.
        let cached = CACHE.with(|cache| {
            let entry = cache.borrow();
            let (name, size, w, coverage) = entry.as_ref()?;
            (name == label && *size == size_px && *w == weight).then_some(*coverage)
        });
        let result = match cached {
            Some(LabelCoverage::Installed(name)) if renders(name) => LabelCoverage::Installed(name),
            Some(LabelCoverage::Unresolved) => LabelCoverage::Unresolved,
            _ => {
                let mut chars: Vec<char> = label.chars().filter(|ch| !ch.is_ascii()).collect();
                chars.sort_unstable();
                chars.dedup();
                text::installed_families()
                    .iter()
                    .find_map(|family| {
                        let name = family.name();
                        if name.trim().is_empty()
                            || !family.coverage(&chars).is_some_and(|count| count > 0)
                            || !renders(name)
                        {
                            return None;
                        }
                        Some(LabelCoverage::Installed(name))
                    })
                    .unwrap_or(LabelCoverage::Unresolved)
            }
        };
        CACHE.with(|cache| {
            *cache.borrow_mut() = Some((label.to_owned(), size_px, weight, result));
        });
        result
    }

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
            #[cfg(target_os = "linux")]
            review_fonts: false,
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

    /// Enable reviewed label families for the isolated application manager.
    pub fn with_review_fonts(self) -> Self {
        #[cfg(target_os = "linux")]
        {
            Self {
                review_fonts: true,
                ..self
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            self
        }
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
            implementation: "anomalyco/rune@01821c6463dc1ca10580438cc78c4b9fc709613a".into(),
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
        #[cfg(target_os = "linux")]
        let state = RuneView {
            review_fonts: self.review_fonts,
            ..state
        };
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
