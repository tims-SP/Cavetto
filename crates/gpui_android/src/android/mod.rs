pub mod dispatcher;
pub mod display;
pub mod platform;
pub mod window;

use android_activity::AndroidApp;
use gpui::Platform;
use parking_lot::Mutex;
use std::rc::Rc;

pub use platform::AndroidPlatform;
pub use window::AndroidWindow;

static ANDROID_APP: Mutex<Option<AndroidApp>> = Mutex::new(None);

/// Registers the active `android_activity::AndroidApp` before calling
/// `gpui_platform::application().run(...)`.
pub fn set_android_app(app: AndroidApp) {
    *ANDROID_APP.lock() = Some(app);
}

/// Returns a clone of the registered `AndroidApp`, if initialized.
pub fn android_app() -> Option<AndroidApp> {
    ANDROID_APP.lock().clone()
}

pub fn current_platform(_headless: bool) -> Rc<dyn Platform> {
    Rc::new(AndroidPlatform::new())
}
