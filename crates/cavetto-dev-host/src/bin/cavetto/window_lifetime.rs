//! Spec: docs/specs/runtime-and-core.md (native owner shutdown).
//! AppKit can terminate the process without returning from the window loop.
use cavetto_dev_host::HostLifetime;
use cavetto_runtime::CavettoRuntime;
use parking_lot::Mutex;
use std::sync::{Arc, OnceLock, Weak};

static WINDOWS: Mutex<Vec<HostLifetime>> = Mutex::new(Vec::new());

extern "C" {
    fn atexit(callback: extern "C" fn()) -> std::os::raw::c_int;
}

extern "C" fn close_windows() {
    let hosts = std::mem::take(&mut *WINDOWS.lock());
    // HostLifetime closes the queue and joins the owner outside the registry lock.
    drop(hosts);
}

#[must_use]
pub(super) struct WindowLifetime(Weak<CavettoRuntime>);

impl WindowLifetime {
    pub(super) fn new(host: HostLifetime) -> anyhow::Result<Self> {
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        // SAFETY: This process-lifetime C callback is registered after VM startup.
        // atexit runs in reverse order, before shutdown_shared_engine checks handles.
        if !REGISTERED.get_or_init(|| unsafe { atexit(close_windows) == 0 }) {
            anyhow::bail!("Could not register window shutdown");
        }
        let window = Self(Arc::downgrade(&host.runtime));
        WINDOWS.lock().push(host);
        Ok(window)
    }
}

impl Drop for WindowLifetime {
    fn drop(&mut self) {
        let host = {
            let mut windows = WINDOWS.lock();
            windows
                .iter()
                .position(|host| Arc::as_ptr(&host.runtime) == self.0.as_ptr())
                .map(|index| windows.swap_remove(index))
        };
        drop(host);
    }
}
