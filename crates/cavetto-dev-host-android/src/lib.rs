//! Spec: docs/specs/devtools-and-ci-runbook.md, docs/specs/rune-backend.md (CON-BENCHMARK-MATRIX, CON-ANDROID-RUNE, CTR-DEV-RUNTIME-DESIGN, CTR-REMOTE-DEBUG).
//! RuneActivity registers its JNI handlers and invokes start on the UI thread.
#[cfg(target_os = "android")]
rune::android_main!(android_entry::start);

#[cfg(any(all(target_os = "android", feature = "control-server"), test))]
mod control_slot;
#[cfg(any(target_os = "android", test))]
mod profile_slot;
#[cfg(any(target_os = "android", test))]
mod session_lifetime;
#[cfg(any(target_os = "android", test))]
mod startup_retry;

#[cfg(target_os = "android")]
mod android_entry {
    #[cfg(feature = "control-server")]
    use super::control_slot::{ControlAttachment, ControlSlot, ControlWait};
    use super::profile_slot::{ProfileReservation, ProfileStarts};
    use super::session_lifetime::{Admission, Retirement};
    use super::startup_retry::{Attempt, StartupRetry};
    use cavetto_dev_host::{start_host, BundleSource, HostRuntimeInit, JsQueue};
    use cavetto_rune_host_renderer::RuneUiBackend;
    use cavetto_scene_mutation::{
        contract::HostEvent,
        ui_backend::{UiEventSink, UiWindowSpec},
        Scene,
    };
    use std::{
        ffi::c_void,
        fs,
        path::PathBuf,
        sync::{mpsc::Sender, Arc, Mutex},
    };

    #[cfg(feature = "control-server")]
    static DEV_CONTROL: ControlSlot = ControlSlot::new();
    static PROFILE_STARTS: ProfileStarts = ProfileStarts::new();
    type Mount = Box<dyn FnOnce() -> bool + Send>;
    static RETRY: Mutex<StartupRetry<BootRequest, Mount>> = Mutex::new(StartupRetry::new());

    struct BootRequest {
        data_dir: PathBuf,
        framework: String,
        use_tls: bool,
    }

    fn retry() -> std::sync::MutexGuard<'static, StartupRetry<BootRequest, Mount>> {
        RETRY.lock().unwrap_or_else(|error| error.into_inner())
    }

    // The JNI entry returns before the first Surface exists. Tie both server
    // and JS ownership to the Rune view rather than a stack-local variable.
    struct Resources {
        #[cfg(feature = "control-server")]
        _control: Option<ControlAttachment<'static, cavetto_dev_host::control::ControlServer>>,
        _init: HostRuntimeInit,
        // HostLifetime joins the JS owner and drops its Core before releasing
        // this reservation. The TCP listener can finish before the store does.
        _profile: ProfileReservation<'static>,
    }

    #[cfg(feature = "control-server")]
    impl Resources {
        fn attach_control(
            &mut self,
            wait: &ControlWait<'static>,
            data_dir: &std::path::Path,
            use_tls: bool,
        ) {
            let options = cavetto_dev_host::control::ControlOptions {
                listen: Some("127.0.0.1:8787".into()),
                tls: use_tls,
                ..Default::default()
            };
            match wait.attach(|| options.attach(&self._init, data_dir)) {
                Ok(Some(attachment)) if !wait.is_cancelled() => {
                    let ready = &attachment.server().ready;
                    log_info(&format!("CAVETTO_DEV_HOST_READY:{ready}"));
                    self._control = Some(attachment);
                }
                Ok(_) => {}
                Err(error) if !wait.is_cancelled() => {
                    log_info(&format!("CAVETTO_ANDROID_DEV_ERROR:control: {error}"));
                }
                Err(_) => {}
            }
        }
    }

    struct Session {
        admission: Admission,
        resources: Retirement<Resources>,
        queue: JsQueue,
        #[cfg(feature = "control-server")]
        control_wait: Arc<ControlWait<'static>>,
        // Captures only this instance's wake receiver, never a slot-based handle.
        stop_wake: Box<dyn Fn() + Send + Sync>,
    }

    impl Session {
        fn retire(&self) {
            // Wait only for enqueue, not JS execution or runtime shutdown.
            self.admission.retire_once(|| {
                self.queue.retire_android();
                (self.stop_wake)();
                #[cfg(feature = "control-server")]
                self.control_wait.cancel();
                self.resources.release();
            });
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            self.retire();
        }
    }

    impl UiEventSink for Session {
        fn dispatch_native_events(
            &self,
            generation: u64,
            scene: &Scene,
            events: Vec<HostEvent>,
        ) -> Result<(), String> {
            self.admission
                .run(|| self.queue.dispatch_native_events(generation, scene, events))
        }

        fn dispatch_events(
            &self,
            generation: u64,
            events: Vec<HostEvent>,
            reply: Option<Sender<Result<(), String>>>,
        ) -> Result<(), String> {
            let rejected_reply = reply.clone();
            let mut admitted = false;
            let result = self.admission.run(|| {
                admitted = true;
                self.queue.dispatch_events(generation, events, reply)
            });
            if !admitted {
                if let Err(error) = &result {
                    if let Some(reply) = rejected_reply {
                        let _ = reply.send(Err(error.clone()));
                    }
                }
            }
            result
        }
    }

    fn log_info(message: &str) {
        log::info!(target:"cavetto-dev-host-android", "{message}");
    }

    pub(super) fn start() {
        // Rune calls this only for a fresh native host, after shutting down
        // the previous stack. A late result for its older empty host is stale.
        let stale = {
            let mut retry = retry();
            let previous = retry.ticket();
            retry.cancel(previous)
        };
        drop(stale);
        // The profile may contain private control credentials. Never fall back
        // to a shared temporary directory if Android cannot supply filesDir.
        let Some(files_dir) = rune::android::files_dir().filter(|path| path.is_absolute()) else {
            log_info("CAVETTO_ANDROID_DEV_ERROR:private filesDir unavailable");
            return;
        };
        if fs::create_dir_all(&files_dir).is_err() {
            log_info("CAVETTO_ANDROID_DEV_ERROR:cannot prepare private filesDir");
            return;
        }

        let framework = fs::read_to_string(files_dir.join("framework.txt"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| matches!(s.as_str(), "solid" | "uikit") || s == "foundation")
            .unwrap_or_else(|| "foundation".to_string());
        let use_tls = fs::read_to_string(files_dir.join("tls.txt"))
            .ok()
            .map(|s| s.trim() == "1")
            .unwrap_or(false);

        let request = BootRequest {
            data_dir: files_dir.join(format!("cavetto-dev-data-{framework}")),
            framework,
            use_tls,
        };
        // Even a start that later loses store.lock may have already opened
        // profile services. Keep a duplicate out before those writes.
        let Some(profile) = PROFILE_STARTS.reserve(&request.data_dir) else {
            retry().defer(request);
            log_info("CAVETTO_ANDROID_DEV_REENTRY_REQUIRED");
            return;
        };
        if let Some(mount) = prepare_start(request, profile) {
            mount();
        }
    }

    fn prepare_start(request: BootRequest, profile: ProfileReservation<'static>) -> Option<Mount> {
        let BootRequest {
            data_dir,
            framework,
            use_tls,
        } = request;
        log_info(&format!(
            "CAVETTO_ANDROID_DEV_BOOT:framework={framework}:tls={use_tls}:data_dir={}",
            data_dir.display()
        ));

        // A thread creation failure must occur before there is a runtime to join.
        #[cfg(feature = "control-server")]
        let control_wait = Arc::new(DEV_CONTROL.waiter());
        #[cfg(feature = "control-server")]
        let reaper = {
            let wait = Arc::clone(&control_wait);
            let control_dir = data_dir.clone();
            Retirement::<Resources>::after_registration(move |resources| {
                resources.attach_control(&wait, &control_dir, use_tls);
            })
        };
        #[cfg(not(feature = "control-server"))]
        let reaper = Retirement::<Resources>::new();
        let mut resources = match reaper {
            Ok(resources) => resources,
            Err(error) => {
                log_info(&format!(
                    "CAVETTO_ANDROID_DEV_ERROR:session_reaper: {error}"
                ));
                return None;
            }
        };
        let init = match start_host(
            BundleSource::EmbeddedFramework {
                framework: framework.clone(),
            },
            framework.clone(),
            "debug".into(),
            &data_dir,
            Arc::new(RuneUiBackend::new()),
        ) {
            Ok(init) => init,
            Err(error) => {
                log_info(&format!("CAVETTO_ANDROID_DEV_ERROR:start_host: {error}"));
                return None;
            }
        };

        let backend = Arc::clone(&init.ui_backend);
        let shared = Arc::clone(&init.shared);
        let wake = init.wake_rx.clone();
        let queue = init.js_tx.clone();
        let _ = resources.attach(Resources {
            #[cfg(feature = "control-server")]
            _control: None,
            _init: init,
            _profile: profile,
        });
        let stop_wake = wake.clone();
        let session = Arc::new(Session {
            admission: Admission::new(),
            resources,
            queue,
            #[cfg(feature = "control-server")]
            control_wait,
            stop_wake: Box::new(move || {
                stop_wake.close();
            }),
        });
        Some(Box::new(move || {
            if let Err(error) = backend.run_window(
                UiWindowSpec {
                    title: "cavetto-dev-host-android".to_string(),
                    width_px: 412.0,
                    height_px: 915.0,
                    status_bar_dark: true,
                },
                shared,
                session.clone(),
                wake,
            ) {
                // An unsuccessful backend may still retain the sink Arc.
                session.retire();
                log_info(&format!("CAVETTO_ANDROID_DEV_ERROR:run_window: {error}"));
                return false;
            }
            log_info("CAVETTO_ANDROID_DEV_WINDOW_REGISTERED");
            session.resources.registered();
            true
        }))
    }

    // JNI uses only primitive return values and opaque, unused JNI pointers.
    // Java keeps these methods private to the Activity retry affordance.
    #[no_mangle]
    extern "system" fn Java_app_cavetto_devhost_CavettoDevActivity_pendingStartup(
        _env: *mut c_void,
        _class: *mut c_void,
    ) -> i64 {
        retry().ticket() as i64
    }

    #[no_mangle]
    extern "system" fn Java_app_cavetto_devhost_CavettoDevActivity_prepareStartup(
        _env: *mut c_void,
        _class: *mut c_void,
        ticket: i64,
    ) -> i32 {
        let ticket = ticket as u64;
        checked_startup(ticket, -1, || prepare_retry(ticket))
    }

    fn prepare_retry(ticket: u64) -> i32 {
        let attempt = retry().begin(ticket);
        let request = match attempt {
            Attempt::Prepare(request) => request,
            Attempt::Waiting => return 0,
            Attempt::Ready => return 1,
            Attempt::Stale => return -2,
        };
        let Some(profile) = PROFILE_STARTS.reserve(&request.data_dir) else {
            return if retry().again(ticket, request) {
                0
            } else {
                -2
            };
        };
        let Some(mount) = prepare_start(request, profile) else {
            let mut retry = retry();
            if retry.ticket() != ticket {
                return -2;
            }
            retry.cancel(ticket);
            return -1;
        };
        let result = retry().prepared(ticket, mount);
        if result.is_ok() {
            1
        } else {
            -2
        }
    }

    #[no_mangle]
    extern "system" fn Java_app_cavetto_devhost_CavettoDevActivity_mountStartup(
        _env: *mut c_void,
        _class: *mut c_void,
        ticket: i64,
    ) -> u8 {
        let ticket = ticket as u64;
        checked_startup(ticket, 0, || {
            let mount = retry().commit(ticket);
            mount.is_some_and(|mount| mount()) as u8
        })
    }

    fn checked_startup<T>(ticket: u64, failure: T, start: impl FnOnce() -> T) -> T {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(start)) {
            Ok(result) => result,
            Err(_) => {
                let pending = retry().cancel(ticket);
                drop(pending);
                log_info("CAVETTO_ANDROID_DEV_ERROR:startup retry panicked");
                failure
            }
        }
    }

    #[no_mangle]
    extern "system" fn Java_app_cavetto_devhost_CavettoDevActivity_cancelStartup(
        _env: *mut c_void,
        _class: *mut c_void,
        ticket: i64,
    ) {
        let stale = retry().cancel(ticket as u64);
        drop(stale);
    }
}

#[cfg(not(target_os = "android"))]
pub fn android_crate_info() -> &'static str {
    "cavetto-dev-host-android-rune"
}

#[cfg(test)]
mod tests {
    #[test]
    fn android_app_crate_metadata() {
        #[cfg(not(target_os = "android"))]
        assert_eq!(super::android_crate_info(), "cavetto-dev-host-android-rune");
    }
}
