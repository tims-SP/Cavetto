//! Spec: docs/specs/devtools-and-ci-runbook.md, docs/specs/gpui-backend.md (CON-BENCHMARK-MATRIX, CON-ANDROID-GPUI, CTR-DEV-RUNTIME-DESIGN, CTR-REMOTE-DEBUG)
//! `cavetto-dev-host-android`: Official Zed `v1.30.2` (`crates/cavetto-gpui-android-backend` + `gpui_wgpu`)
//! including `cavetto-gpui-host-renderer`, `CavettoRuntime` and `SqliteEvidenceStore` (`MobileSandboxSqlite`)
//! Android runtime host.

#[cfg(target_os = "android")]
mod android_entry {
    use android_activity::AndroidApp;
    use cavetto_dev_host::{start_host, BundleSource};
    use cavetto_gpui_host_renderer::GpuiUiBackend;
    use cavetto_scene_mutation::ui_backend::UiWindowSpec;
    use std::ffi::CString;
    use std::fs;
    use std::os::raw::{c_char, c_int};
    use std::sync::Arc;

    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    fn log_info(msg: &str) {
        if let (Ok(tag), Ok(text)) = (CString::new("cavetto-dev-host-android"), CString::new(msg)) {
            // SAFETY: tag/text 由 CString::new 成功构造，指针指向以 NUL 结尾且在本调用期间存活的缓冲区；
            // __android_log_write 仅读取这两个 C 字符串与有效优先级值 4。
            unsafe {
                __android_log_write(4, tag.as_ptr(), text.as_ptr());
            }
        }
    }

    struct AndroidLogSink;

    impl log::Log for AndroidLogSink {
        fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
            metadata.level() <= log::Level::Info
        }

        fn log(&self, record: &log::Record<'_>) {
            if !self.enabled(record.metadata()) {
                return;
            }
            let prio = match record.level() {
                log::Level::Error => 6,
                log::Level::Warn => 5,
                log::Level::Info => 4,
                log::Level::Debug => 3,
                log::Level::Trace => 2,
            };
            let msg = format!("[{}] {}", record.target(), record.args());
            if let (Ok(tag), Ok(text)) = (CString::new("cavetto-rust"), CString::new(msg)) {
                // SAFETY: tag/text 由 CString::new 成功构造，指针指向以 NUL 结尾且在本调用期间存活的缓冲区；
                // prio 由日志级别映射为 5/6, __android_log_write 仅读取 C 字符串。
                unsafe {
                    __android_log_write(prio, tag.as_ptr(), text.as_ptr());
                }
            }
        }

        fn flush(&self) {}
    }

    static ANDROID_LOGGER: AndroidLogSink = AndroidLogSink;

    #[no_mangle]
    #[expect(improper_ctypes_definitions, reason = "android_main signature is fixed by the Android/GPUI entry-point contract over the C ABI")]
    pub extern "C" fn android_main(app: AndroidApp) {
        let _ = log::set_logger(&ANDROID_LOGGER);
        log::set_max_level(log::LevelFilter::Info);
        // The profile may contain private control credentials. Never fall back
        // to a shared temporary directory if Android cannot supply filesDir.
        let Some(files_dir) = app.internal_data_path().filter(|path| path.is_absolute()) else {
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
            .filter(|s| {
                matches!(s.as_str(), "solid" | "uikit")
                    || s == "foundation"
            })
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

        cavetto_gpui_android_backend::set_android_app(app);

        let init = match start_host(
            BundleSource::EmbeddedFramework {
                framework: framework.clone(),
            },
            framework.clone(),
            "debug".into(),
            &data_dir,
            Arc::new(GpuiUiBackend::new()),
        ) {
            Ok(init) => init,
            Err(error) => {
                log_info(&format!(
                    "CAVETTO_ANDROID_DEV_ERROR:start_host: {error}"
                ));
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
            match options.attach(&init, &data_dir) {
                Ok(server) => {
                    if let Some(server) = &server {
                        let mut ready = server.ready.clone();
                        ready["gpui_backend"] = init.ui_backend.identity().backend_label.into();
                        log_info(&format!("CAVETTO_DEV_HOST_READY:{ready}"));
                    }
                    server
                }
                Err(error) => {
                    log_info(&format!("CAVETTO_ANDROID_DEV_ERROR:control: {error}"));
                    return;
                }
            }
        };
        if let Err(error) = init.ui_backend.run_window(
            UiWindowSpec {
                title: "cavetto-dev-host-android".to_string(),
                width_px: 412.0,
                height_px: 915.0,
                status_bar_dark: true,
            },
            init.shared,
            Arc::new(init.js_tx),
            init.wake_rx,
        ) {
            log_info(&format!("CAVETTO_ANDROID_DEV_ERROR:run_window: {error}"));
            return;
        }
        log_info("CAVETTO_ANDROID_DEV_WINDOW_OPENED");
    }
}

#[cfg(not(target_os = "android"))]
pub fn android_crate_info() -> &'static str {
    "cavetto-dev-host-android-v1.30.2"
}

#[cfg(test)]
mod tests {
    #[test]
    fn android_app_crate_metadata() {
        #[cfg(not(target_os = "android"))]
        assert_eq!(super::android_crate_info(), "cavetto-dev-host-android-v1.30.2");
    }
}
