use super::android_app;
use super::dispatcher::AndroidDispatcher;
use super::display::AndroidDisplay;
use super::window::{AndroidWindow, AndroidWindowState};
use android_activity::input::{InputEvent, KeyAction, Keycode, MotionAction};
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent};
use anyhow::anyhow;
use futures::channel::oneshot;
use gpui::{
    Action, AnyWindowHandle, AppLifecyclePhase, BackgroundExecutor, ClipboardItem, CursorStyle,
    DummyKeyboardMapper, ForegroundExecutor, KeyDownEvent, Keymap, Keystroke, Menu, MenuItem,
    Modifiers, OperatingSystem, PathPromptOptions, Platform, PlatformDisplay, PlatformInfo,
    PlatformKeyboardLayout, PlatformKeyboardMapper, PlatformTarget, PlatformTextSystem,
    PlatformWindow, PowerMode, Result, Task, ThermalState, TouchEvent, TouchId, TouchPhase,
    WindowAppearance, WindowParams, px, point,
};
use gpui_wgpu::{CosmicTextSystem, GpuContext};
use parking_lot::Mutex;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct AndroidKeyboardLayout;

impl PlatformKeyboardLayout for AndroidKeyboardLayout {
    fn id(&self) -> &str {
        "android-default"
    }

    fn name(&self) -> &str {
        "Android Default"
    }
}

pub(crate) struct AndroidPlatformState {
    app: AndroidApp,
    dispatcher: Arc<AndroidDispatcher>,
    background_executor: BackgroundExecutor,
    foreground_executor: ForegroundExecutor,
    text_system: Arc<dyn PlatformTextSystem>,
    gpu_context: GpuContext,
    windows: RefCell<Vec<Weak<AndroidWindowState>>>,
    clipboard: Mutex<Option<ClipboardItem>>,
    app_lifecycle: RefCell<Option<Box<dyn FnMut(AppLifecyclePhase)>>>,
    memory_warning: RefCell<Option<Box<dyn FnMut()>>>,
    quit_cb: RefCell<Option<Box<dyn FnMut() -> bool>>>,
    running: Cell<bool>,
}

pub struct AndroidPlatform(Rc<AndroidPlatformState>);

impl Default for AndroidPlatform {
    fn default() -> Self {
        Self::new()
    }
}

fn collect_android_system_fonts() -> Vec<Cow<'static, [u8]>> {
    let dirs = ["/system/fonts", "/product/fonts", "/system_ext/fonts"];
    let preferred_prefixes = [
        "Roboto",
        "DroidSans",
        "NotoSans",
        "NotoSerif",
        "CutiveMono",
    ];
    let mut preferred_blobs: Vec<Cow<'static, [u8]>> = Vec::new();
    let mut fallback_blobs: Vec<Cow<'static, [u8]>> = Vec::new();

    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase());
            if !matches!(ext.as_deref(), Some("ttf" | "otf")) {
                continue;
            }
            let fname = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let is_preferred = preferred_prefixes
                .iter()
                .any(|prefix| fname.starts_with(prefix));
            if let Ok(meta) = fs::metadata(&path) {
                if meta.len() > 4 * 1024 * 1024 {
                    continue;
                }
            }
            if is_preferred && preferred_blobs.len() < 24 {
                if let Ok(bytes) = fs::read(&path) {
                    preferred_blobs.push(Cow::Owned(bytes));
                }
            } else if fallback_blobs.len() < 8 {
                if let Ok(bytes) = fs::read(&path) {
                    fallback_blobs.push(Cow::Owned(bytes));
                }
            }
        }
    }

    if !preferred_blobs.is_empty() {
        preferred_blobs
    } else {
        fallback_blobs
    }
}

fn build_android_text_system() -> Arc<dyn PlatformTextSystem> {
    let probe = CosmicTextSystem::new("Roboto");
    if probe.font_id(&gpui::font(".SystemUIFont")).is_ok() {
        log::info!("cavetto_gpui_android: resolved .SystemUIFont via default FontSystem");
        return Arc::new(probe);
    }

    let font_blobs = collect_android_system_fonts();
    log::info!(
        "cavetto_gpui_android: loaded {} system font file(s) from /system/fonts",
        font_blobs.len()
    );
    if !font_blobs.is_empty() {
        if let Err(err) = probe.add_fonts(font_blobs.clone()) {
            log::warn!("cavetto_gpui_android: add_fonts error: {err:#}");
        }
    }

    if probe.font_id(&gpui::font(".SystemUIFont")).is_ok() {
        log::info!("cavetto_gpui_android: resolved .SystemUIFont -> Roboto");
        return Arc::new(probe);
    }

    let names = probe.all_font_names();
    log::info!("cavetto_gpui_android: available font families: {:?}", &names[..names.len().min(12)]);
    let preferred_families = ["Roboto", "Roboto Flex", "Noto Sans", "Droid Sans"];
    let chosen = preferred_families
        .iter()
        .map(|s| (*s).to_string())
        .chain(names.into_iter())
        .find(|fam| probe.font_id(&gpui::font(fam.clone())).is_ok())
        .unwrap_or_else(|| "Roboto".to_string());

    log::info!("cavetto_gpui_android: selected system_font_fallback={chosen}");
    let ts = CosmicTextSystem::new_without_system_fonts(&chosen);
    if !font_blobs.is_empty() {
        let _ = ts.add_fonts(font_blobs);
    }
    Arc::new(ts)
}

impl AndroidPlatform {
    pub fn new() -> Self {
        let app = android_app()
            .expect("cavetto_gpui_android_backend::set_android_app(app) must be called before creating AndroidPlatform");
        let waker = app.create_waker();
        let dispatcher = Arc::new(AndroidDispatcher::new(waker));
        let background_executor = BackgroundExecutor::new(dispatcher.clone());
        let foreground_executor = ForegroundExecutor::new(dispatcher.clone());
        let text_system = build_android_text_system();

        Self(Rc::new(AndroidPlatformState {
            app,
            dispatcher,
            background_executor,
            foreground_executor,
            text_system,
            gpu_context: Rc::new(RefCell::new(None)),
            windows: RefCell::new(Vec::new()),
            clipboard: Mutex::new(None),
            app_lifecycle: RefCell::new(None),
            memory_warning: RefCell::new(None),
            quit_cb: RefCell::new(None),
            running: Cell::new(false),
        }))
    }
}

impl AndroidPlatformState {
    fn with_windows(&self, mut f: impl FnMut(&AndroidWindowState)) {
        self.windows.borrow_mut().retain(|w| w.strong_count() > 0);
        let snap = self.windows.borrow().clone();
        for weak in snap {
            if let Some(win) = weak.upgrade() {
                f(&win);
            }
        }
    }

    fn emit_lifecycle(&self, phase: AppLifecyclePhase) {
        let cb = self.app_lifecycle.borrow_mut().take();
        if let Some(mut cb) = cb {
            cb(phase);
            let mut slot = self.app_lifecycle.borrow_mut();
            if slot.is_none() {
                *slot = Some(cb);
            }
        }
    }

    fn emit_memory_warning(&self) {
        let cb = self.memory_warning.borrow_mut().take();
        if let Some(mut cb) = cb {
            cb();
            let mut slot = self.memory_warning.borrow_mut();
            if slot.is_none() {
                *slot = Some(cb);
            }
        }
    }

    fn drain_input_events(&self) {
        let Ok(mut iter) = self.app.input_events_iter() else {
            return;
        };
        while iter.next(|event| match event {
            InputEvent::MotionEvent(motion) => {
                let action = motion.action();
                let phase = match action {
                    MotionAction::Down | MotionAction::PointerDown => Some(TouchPhase::Started),
                    MotionAction::Move => Some(TouchPhase::Moved),
                    MotionAction::Up | MotionAction::PointerUp => Some(TouchPhase::Ended),
                    MotionAction::Cancel => Some(TouchPhase::Cancelled),
                    _ => None,
                };
                if let Some(phase) = phase {
                    let action_idx = motion.pointer_index();
                    let pointers: Vec<_> = motion.pointers().collect();
                    let target_ptrs: Vec<_> = if matches!(
                        action,
                        MotionAction::Down
                            | MotionAction::Up
                            | MotionAction::PointerDown
                            | MotionAction::PointerUp
                    ) {
                        pointers.get(action_idx).into_iter().collect()
                    } else {
                        pointers.iter().collect()
                    };
                    for ptr in target_ptrs {
                        let pid = TouchId(ptr.pointer_id() as u64);
                        let raw_x = ptr.x();
                        let raw_y = ptr.y();
                        self.with_windows(|win| {
                            let scale = win.scale_factor.get();
                            let pos = point(px(raw_x / scale), px(raw_y / scale));
                            log::info!(
                                "cavetto_gpui_android: touch phase={phase:?} raw=({raw_x},{raw_y}) scale={scale} dp=({},{})",
                                raw_x / scale,
                                raw_y / scale
                            );
                            win.dispatch_input(gpui::PlatformInput::Touch(TouchEvent {
                                id: pid,
                                phase,
                                position: pos,
                                predicted_position: None,
                                force: Some(ptr.pressure().clamp(0.0, 1.0)),
                            }));
                        });
                    }
                    InputStatus::Handled
                } else {
                    InputStatus::Unhandled
                }
            }
            InputEvent::KeyEvent(key) => {
                if key.action() == KeyAction::Down {
                    let kc = key.key_code();
                    if kc == Keycode::Back {
                        let mut handled = false;
                        self.with_windows(|win| {
                            if win.trigger_back_if_enabled() {
                                handled = true;
                            }
                        });
                        if handled {
                            return InputStatus::Handled;
                        }
                    }
                    if let Some((key_str, key_char)) = map_android_keycode(kc) {
                        let kd = KeyDownEvent {
                            keystroke: Keystroke {
                                modifiers: Modifiers::default(),
                                key: key_str,
                                key_char,
                            },
                            is_held: key.repeat_count() > 0,
                            prefer_character_input: false,
                        };
                        self.with_windows(|win| {
                            win.dispatch_input(gpui::PlatformInput::KeyDown(kd.clone()));
                        });
                        return InputStatus::Handled;
                    }
                }
                InputStatus::Unhandled
            }
            _ => InputStatus::Unhandled,
        }) {}
    }
}

fn map_android_keycode(code: Keycode) -> Option<(String, Option<String>)> {
    match code {
        Keycode::Del => Some(("backspace".into(), None)),
        Keycode::Enter | Keycode::NumpadEnter => Some(("enter".into(), None)),
        Keycode::Tab => Some(("tab".into(), None)),
        Keycode::Escape => Some(("escape".into(), None)),
        Keycode::Space => Some(("space".into(), Some(" ".into()))),
        Keycode::DpadUp => Some(("up".into(), None)),
        Keycode::DpadDown => Some(("down".into(), None)),
        Keycode::DpadLeft => Some(("left".into(), None)),
        Keycode::DpadRight => Some(("right".into(), None)),
        Keycode::A => Some(("a".into(), Some("a".into()))),
        Keycode::B => Some(("b".into(), Some("b".into()))),
        Keycode::C => Some(("c".into(), Some("c".into()))),
        Keycode::D => Some(("d".into(), Some("d".into()))),
        Keycode::E => Some(("e".into(), Some("e".into()))),
        Keycode::F => Some(("f".into(), Some("f".into()))),
        Keycode::G => Some(("g".into(), Some("g".into()))),
        Keycode::H => Some(("h".into(), Some("h".into()))),
        Keycode::I => Some(("i".into(), Some("i".into()))),
        Keycode::J => Some(("j".into(), Some("j".into()))),
        Keycode::K => Some(("k".into(), Some("k".into()))),
        Keycode::L => Some(("l".into(), Some("l".into()))),
        Keycode::M => Some(("m".into(), Some("m".into()))),
        Keycode::N => Some(("n".into(), Some("n".into()))),
        Keycode::O => Some(("o".into(), Some("o".into()))),
        Keycode::P => Some(("p".into(), Some("p".into()))),
        Keycode::Q => Some(("q".into(), Some("q".into()))),
        Keycode::R => Some(("r".into(), Some("r".into()))),
        Keycode::S => Some(("s".into(), Some("s".into()))),
        Keycode::T => Some(("t".into(), Some("t".into()))),
        Keycode::U => Some(("u".into(), Some("u".into()))),
        Keycode::V => Some(("v".into(), Some("v".into()))),
        Keycode::W => Some(("w".into(), Some("w".into()))),
        Keycode::X => Some(("x".into(), Some("x".into()))),
        Keycode::Y => Some(("y".into(), Some("y".into()))),
        Keycode::Z => Some(("z".into(), Some("z".into()))),
        Keycode::Keycode0 => Some(("0".into(), Some("0".into()))),
        Keycode::Keycode1 => Some(("1".into(), Some("1".into()))),
        Keycode::Keycode2 => Some(("2".into(), Some("2".into()))),
        Keycode::Keycode3 => Some(("3".into(), Some("3".into()))),
        Keycode::Keycode4 => Some(("4".into(), Some("4".into()))),
        Keycode::Keycode5 => Some(("5".into(), Some("5".into()))),
        Keycode::Keycode6 => Some(("6".into(), Some("6".into()))),
        Keycode::Keycode7 => Some(("7".into(), Some("7".into()))),
        Keycode::Keycode8 => Some(("8".into(), Some("8".into()))),
        Keycode::Keycode9 => Some(("9".into(), Some("9".into()))),
        _ => None,
    }
}

impl Platform for AndroidPlatform {
    fn platform_info(&self) -> PlatformInfo {
        PlatformInfo {
            os: OperatingSystem::Android,
            target: PlatformTarget::Native,
        }
    }

    fn background_executor(&self) -> BackgroundExecutor {
        self.0.background_executor.clone()
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.0.foreground_executor.clone()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        Arc::clone(&self.0.text_system)
    }

    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        assert!(!self.0.running.replace(true), "AndroidPlatform is already running");
        let mut finish_cb = Some(on_finish_launching);
        let mut should_exit = false;
        let mut last_frame_at = Instant::now() - Duration::from_millis(20);

        while !should_exit {
            let has_pending_frame = {
                let mut pending = false;
                self.0.with_windows(|win| {
                    if win.frame_pending.get() {
                        pending = true;
                    }
                });
                pending
            };
            let poll_timeout = if has_pending_frame {
                Duration::from_millis(8)
            } else {
                Duration::from_millis(50)
            };

            self.0.app.poll_events(Some(poll_timeout), |event| match event {
                PollEvent::Main(main_event) => match main_event {
                    MainEvent::InitWindow { .. } => {
                        if let Some(nw) = self.0.app.native_window() {
                            if let Some(cb) = finish_cb.take() {
                                cb();
                            } else {
                                self.0.with_windows(|win| {
                                    if let Err(err) = win.attach_native_window(nw.clone()) {
                                        log::error!("cavetto_gpui_android: attach_native_window failed: {err:#}");
                                    }
                                });
                            }
                        }
                    }
                    MainEvent::WindowResized { .. }
                    | MainEvent::ConfigChanged { .. }
                    | MainEvent::ContentRectChanged { .. } => {
                        self.0.with_windows(|win| win.handle_resize());
                    }
                    MainEvent::TerminateWindow { .. } => {
                        self.0.with_windows(|win| win.detach_native_window());
                    }
                    MainEvent::Start => {
                        self.0.emit_lifecycle(AppLifecyclePhase::Foreground);
                    }
                    MainEvent::Resume { .. } => {
                        self.0.with_windows(|win| win.notify_active(true));
                        self.0.emit_lifecycle(AppLifecyclePhase::Active);
                    }
                    MainEvent::Pause => {
                        self.0.with_windows(|win| win.notify_active(false));
                        self.0.emit_lifecycle(AppLifecyclePhase::Inactive);
                    }
                    MainEvent::Stop => {
                        self.0.with_windows(|win| win.notify_active(false));
                        self.0.emit_lifecycle(AppLifecyclePhase::Background);
                    }
                    MainEvent::LowMemory => {
                        self.0.emit_memory_warning();
                    }
                    MainEvent::Destroy => {
                        if let Some(mut cb) = self.0.quit_cb.borrow_mut().take() {
                            cb();
                        }
                        should_exit = true;
                    }
                    MainEvent::InputAvailable => {
                        self.0.drain_input_events();
                    }
                    _ => {}
                },
                PollEvent::Wake => {}
                _ => {}
            });

            self.0.drain_input_events();
            self.0.dispatcher.drain_main_thread();

            let now = Instant::now();
            if now.duration_since(last_frame_at) >= Duration::from_millis(16) {
                last_frame_at = now;
                self.0.with_windows(|win| win.service_frame());
            }
        }
    }

    fn quit(&self) {}

    fn restart(&self, _binary_path: Option<PathBuf>, _arguments: Vec<std::ffi::OsString>) {}

    fn activate(&self, _ignoring_other_apps: bool) {}

    fn hide(&self) {}

    fn hide_other_apps(&self) {}

    fn unhide_other_apps(&self) {}

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        let mut out = Vec::new();
        if let Some(nw) = self.0.app.native_window() {
            let density = self.0.app.config().density().unwrap_or(420) as f32;
            out.push(Rc::new(AndroidDisplay::new(
                nw.width(),
                nw.height(),
                (density / 160.0).max(1.0),
            )) as Rc<dyn PlatformDisplay>);
        } else {
            out.push(Rc::new(AndroidDisplay::new(1080, 1920, 2.625)) as Rc<dyn PlatformDisplay>);
        }
        out
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        self.displays().into_iter().next()
    }

    fn on_displays_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn active_window(&self) -> Option<AnyWindowHandle> {
        None
    }

    fn open_window(
        &self,
        handle: AnyWindowHandle,
        options: WindowParams,
    ) -> anyhow::Result<Box<dyn PlatformWindow>> {
        let win = AndroidWindow::new(
            handle,
            options,
            self.0.app.clone(),
            self.0.app.create_waker(),
            Rc::clone(&self.0.gpu_context),
        )?;
        self.0.windows.borrow_mut().push(Rc::downgrade(&win.state()));
        Ok(Box::new(win))
    }

    fn window_appearance(&self) -> WindowAppearance {
        WindowAppearance::Dark
    }

    fn open_url(&self, _url: &str) {}

    fn on_open_urls(&self, _callback: Box<dyn FnMut(Vec<String>)>) {}

    fn register_url_scheme(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }

    fn prompt_for_paths(
        &self,
        _options: PathPromptOptions,
    ) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(Err(anyhow!("Android file picker requires Activity Intent JNI")));
        rx
    }

    fn prompt_for_new_path(
        &self,
        _directory: &Path,
        _suggested_name: Option<&str>,
    ) -> oneshot::Receiver<Result<Option<PathBuf>>> {
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(Err(anyhow!("Android save picker requires Activity Intent JNI")));
        rx
    }

    fn can_select_mixed_files_and_dirs(&self) -> bool {
        false
    }

    fn reveal_path(&self, _path: &Path) {}

    fn open_with_system(&self, _path: &Path) {}

    fn on_quit(&self, callback: Box<dyn FnMut() -> bool>) {
        *self.0.quit_cb.borrow_mut() = Some(callback);
    }

    fn on_reopen(&self, _callback: Box<dyn FnMut()>) {}

    fn on_system_sleep(&self, _callback: Box<dyn FnMut()>) {}

    fn on_system_wake(&self, _callback: Box<dyn FnMut()>) {}

    fn on_app_lifecycle(&self, callback: Box<dyn FnMut(AppLifecyclePhase)>) {
        *self.0.app_lifecycle.borrow_mut() = Some(callback);
    }

    fn on_memory_warning(&self, callback: Box<dyn FnMut()>) {
        *self.0.memory_warning.borrow_mut() = Some(callback);
    }

    fn set_menus(&self, _menus: Vec<Menu>, _keymap: &Keymap) {}

    fn set_dock_menu(&self, _menu: Vec<MenuItem>, _keymap: &Keymap) {}

    fn on_app_menu_action(&self, _callback: Box<dyn FnMut(&dyn Action)>) {}

    fn on_will_open_app_menu(&self, _callback: Box<dyn FnMut()>) {}

    fn on_validate_app_menu_command(&self, _callback: Box<dyn FnMut(&dyn Action) -> bool>) {}

    fn thermal_state(&self) -> ThermalState {
        ThermalState::Nominal
    }

    fn on_thermal_state_change(&self, _callback: Box<dyn FnMut()>) {}

    fn prevent_idle_sleep(&self, _reason: &str) -> Task<Result<gpui::ActivityGuard>> {
        Task::ready(Ok(gpui::ActivityGuard::noop()))
    }

    fn power_mode(&self) -> PowerMode {
        PowerMode::Unknown
    }

    fn app_path(&self) -> Result<PathBuf> {
        self.0
            .app
            .internal_data_path()
            .ok_or_else(|| anyhow!("Android internal_data_path unavailable"))
    }

    fn path_for_auxiliary_executable(&self, name: &str) -> Result<PathBuf> {
        Ok(self.app_path()?.join(name))
    }

    fn set_cursor_style(&self, _style: CursorStyle) {}

    fn hide_cursor_until_mouse_moves(&self) {}

    fn is_cursor_visible(&self) -> bool {
        false
    }

    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }

    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        self.0.clipboard.lock().clone()
    }

    fn write_to_clipboard(&self, item: ClipboardItem) {
        *self.0.clipboard.lock() = Some(item);
    }

    fn write_credentials(&self, _url: &str, _username: &str, _password: &[u8]) -> Task<Result<()>> {
        Task::ready(Err(anyhow!("Android Keystore JNI binding required")))
    }

    fn read_credentials(&self, _url: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        Task::ready(Err(anyhow!("Android Keystore JNI binding required")))
    }

    fn delete_credentials(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Err(anyhow!("Android Keystore JNI binding required")))
    }

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(AndroidKeyboardLayout)
    }

    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        Rc::new(DummyKeyboardMapper)
    }

    fn on_keyboard_layout_change(&self, _callback: Box<dyn FnMut()>) {}
}
