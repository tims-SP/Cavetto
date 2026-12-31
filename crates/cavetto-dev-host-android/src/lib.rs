//! Spec: docs/specs/devtools-and-ci-runbook.md, docs/specs/rune-backend.md (CON-BENCHMARK-MATRIX, CON-ANDROID-RUNE, CTR-DEV-RUNTIME-DESIGN, CTR-REMOTE-DEBUG).
//! RuneActivity registers its JNI handlers and invokes start on the UI thread.
#[cfg(target_os = "android")]
rune::android_main!(android_entry::start);

#[cfg(target_os = "android")]
mod android_entry {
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

    // The JNI entry returns before the first Surface exists. Tie both server
    // and JS ownership to the Rune view rather than a stack-local variable.
    struct Session {
        #[cfg(feature = "control-server")]
        _control: Option<cavetto_dev_host::control::ControlServer>,
        _runtime: HostLifetime,
        queue: JsQueue,
    }

    impl UiEventSink for Session {
        fn dispatch_native_events(
            &self,
            generation: u64,
            scene: &Scene,
            events: Vec<HostEvent>,
        ) -> Result<(), String> {
            self.queue.dispatch_native_events(generation, scene, events)
        }

        fn dispatch_events(
            &self,
            generation: u64,
            events: Vec<HostEvent>,
            reply: Option<Sender<Result<(), String>>>,
        ) -> Result<(), String> {
            self.queue.dispatch_events(generation, events, reply)
        }
    }

    fn log_info(message: &str) {
        log::info!(target:"cavetto-dev-host-android", "{message}");
    }

    /// Dev-control port; other processes on the device, such as MT MCP, may
    /// occupy it. The user may override it in Settings.
    const DEFAULT_CONTROL_PORT: u16 = 8686;
    const CONTROL_PORT_ATTEMPTS: u16 = 10;

    fn configured_control_port(data_dir: &std::path::Path) -> u16 {
        std::fs::read_to_string(data_dir.join("system/presentation/control-port"))
            .ok()
            .and_then(|text| text.trim().parse::<u16>().ok())
            .filter(|port| *port >= 1024)
            .unwrap_or(DEFAULT_CONTROL_PORT)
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
            let mut attached = None;
            let mut last_error = None;
            let preferred_port = configured_control_port(&data_dir);
            for port in (0..CONTROL_PORT_ATTEMPTS)
                .map(|offset| preferred_port.saturating_add(offset))
                .chain(std::iter::once(0))
            {
                let options = cavetto_dev_host::control::ControlOptions {
                    listen: Some(format!("127.0.0.1:{port}")),
                    tls: use_tls,
                    ..Default::default()
                };
                match options.attach(&init, &data_dir) {
                    Ok(server) => {
                        if let Some(server) = &server {
                            let mut ready = server.ready.clone();
                            ready["ui_backend"] = init.ui_backend.identity().backend_id.into();
                            log_info(&format!("CAVETTO_DEV_HOST_READY:{ready}"));
                        }
                        attached = server;
                        break;
                    }
                    Err(error) if error.contains("in use") => {
                        log_info(&format!(
                            "CAVETTO_ANDROID_DEV_WARNING:control port {port} busy: {error}"
                        ));
                        last_error = Some(error);
                    }
                    Err(error) => {
                        log_info(&format!("CAVETTO_ANDROID_DEV_ERROR:control: {error}"));
                        last_error = Some(error);
                        break;
                    }
                }
            }
            if attached.is_none() {
                match last_error {
                    Some(error) => log_info(&format!(
                        "CAVETTO_ANDROID_DEV_WARNING:control unavailable; continuing without control server: {error}"
                    )),
                    None => log_info(
                        "CAVETTO_ANDROID_DEV_WARNING:control unavailable; continuing without control server",
                    ),
                }
            }
            attached
        };
        if let Err(error) = init.ui_backend.run_window(
            UiWindowSpec {
                title: "cavetto-dev-host-android".to_string(),
                width_px: 412.0,
                height_px: 915.0,
                status_bar_dark: true,
            },
            init.shared,
            Arc::new(Session {
                #[cfg(feature = "control-server")]
                _control,
                _runtime: init.lifetime,
                queue: init.js_tx,
            }),
            init.wake_rx,
        ) {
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
