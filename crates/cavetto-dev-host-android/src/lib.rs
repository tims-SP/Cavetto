//! Spec: docs/specs/devtools-and-ci-runbook.md, docs/specs/rune-backend.md (CON-BENCHMARK-MATRIX, CON-ANDROID-RUNE, CTR-DEV-RUNTIME-DESIGN, CTR-REMOTE-DEBUG).
//! RuneActivity registers its JNI handlers and invokes start on the UI thread.
#[cfg(target_os = "android")]
rune::android_main!(android_entry::start);

#[cfg(any(all(target_os = "android", feature = "control-server"), test))]
mod control_slot;
#[cfg(any(target_os = "android", test))]
mod session_lifetime;

#[cfg(target_os = "android")]
mod android_entry {
    #[cfg(feature = "control-server")]
    use super::control_slot::{ControlAttachment, ControlSlot};
    use super::session_lifetime::{Admission, Retirement};
    use cavetto_dev_host::{start_host, BundleSource, HostLifetime, JsQueue};
    use cavetto_rune_host_renderer::RuneUiBackend;
    use cavetto_scene_mutation::{
        contract::HostEvent,
        ui_backend::{UiEventSink, UiWindowSpec},
        Scene,
    };
    use std::{
        fs,
        sync::{mpsc::Sender, Arc},
    };

    #[cfg(feature = "control-server")]
    static DEV_CONTROL: ControlSlot = ControlSlot::new();

    // The JNI entry returns before the first Surface exists. Tie both server
    // and JS ownership to the Rune view rather than a stack-local variable.
    struct Resources {
        #[cfg(feature = "control-server")]
        _control: Option<ControlAttachment<'static, cavetto_dev_host::control::ControlServer>>,
        _runtime: HostLifetime,
    }

    struct Session {
        admission: Admission,
        resources: Retirement<Resources>,
        queue: JsQueue,
        // Captures only this instance's wake receiver, never a slot-based handle.
        stop_wake: Box<dyn Fn() + Send + Sync>,
    }

    impl Session {
        fn retire(&self) {
            // Wait only for enqueue, not JS execution or runtime shutdown.
            self.admission.retire_once(|| {
                self.queue.retire_android();
                (self.stop_wake)();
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

        let data_dir = files_dir.join(format!("cavetto-dev-data-{framework}"));
        log_info(&format!(
            "CAVETTO_ANDROID_DEV_BOOT:framework={framework}:tls={use_tls}:data_dir={}",
            data_dir.display()
        ));

        // A thread creation failure must occur before there is a runtime to join.
        let mut resources = match Retirement::<Resources>::new() {
            Ok(resources) => resources,
            Err(error) => {
                log_info(&format!(
                    "CAVETTO_ANDROID_DEV_ERROR:session_reaper: {error}"
                ));
                return;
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
                return;
            }
        };

        #[cfg(feature = "control-server")]
        let _control = {
            let options = cavetto_dev_host::control::ControlOptions {
                listen: Some("127.0.0.1:8787".into()),
                tls: use_tls,
                ..Default::default()
            };
            match DEV_CONTROL.try_attach(|| options.attach(&init, &data_dir)) {
                Ok(Some(attachment)) => {
                    let mut ready = attachment.server().ready.clone();
                    ready["ui_backend"] = init.ui_backend.identity().backend_id.into();
                    log_info(&format!("CAVETTO_DEV_HOST_READY:{ready}"));
                    Some(attachment)
                }
                Ok(None) => {
                    log_info("CAVETTO_ANDROID_DEV_CONTROL_UNAVAILABLE:previous session");
                    None
                }
                Err(error) => {
                    // The control endpoint is optional. If the address is
                    // still held, keep the application usable without it.
                    log_info(&format!("CAVETTO_ANDROID_DEV_ERROR:control: {error}"));
                    None
                }
            }
        };
        // This fresh owner is attached once; all following early returns retire
        // the control server and runtime on its already-running worker.
        let _ = resources.attach(Resources {
            #[cfg(feature = "control-server")]
            _control,
            _runtime: init.lifetime,
        });
        let wake = init.wake_rx.clone();
        let session = Arc::new(Session {
            admission: Admission::new(),
            resources,
            queue: init.js_tx,
            stop_wake: Box::new(move || {
                wake.close();
            }),
        });
        if let Err(error) = init.ui_backend.run_window(
            UiWindowSpec {
                title: "cavetto-dev-host-android".to_string(),
                width_px: 412.0,
                height_px: 915.0,
                status_bar_dark: true,
            },
            init.shared,
            session.clone(),
            init.wake_rx,
        ) {
            // An unsuccessful backend may still retain the sink Arc.
            session.retire();
            log_info(&format!("CAVETTO_ANDROID_DEV_ERROR:run_window: {error}"));
            return;
        }
        log_info("CAVETTO_ANDROID_DEV_WINDOW_REGISTERED");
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
