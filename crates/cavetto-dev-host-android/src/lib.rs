//! `cavetto-dev-host-android`: Official Zed `v1.30.2` (`crates/cavetto-gpui-android-backend` + `gpui_wgpu`)
//! + `cavetto-gpui-host-renderer` + `DevRuntimeCore` + `SqliteEvidenceStore` (`MobileSandboxSqlite`)
//! Android runtime host.

#[cfg(target_os = "android")]
mod android_entry {
    use android_activity::AndroidApp;
    use gpui::{prelude::*, App, Context, WindowOptions};
    use cavetto_dev_host::{start_dev_host, BundleSource, RootHostView};
    use std::ffi::CString;
    use std::fs;
    use std::os::raw::{c_char, c_int};
    use std::path::PathBuf;

    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    fn log_info(msg: &str) {
        if let (Ok(tag), Ok(text)) = (CString::new("cavetto-dev-host-android"), CString::new(msg)) {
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
                unsafe {
                    __android_log_write(prio, tag.as_ptr(), text.as_ptr());
                }
            }
        }

        fn flush(&self) {}
    }

    static ANDROID_LOGGER: AndroidLogSink = AndroidLogSink;

    #[no_mangle]
    #[allow(improper_ctypes_definitions)]
    pub extern "C" fn android_main(app: AndroidApp) {
        let _ = log::set_logger(&ANDROID_LOGGER);
        log::set_max_level(log::LevelFilter::Info);
        let files_dir = app
            .internal_data_path()
            .unwrap_or_else(|| PathBuf::from("/data/local/tmp/cavetto-dev-host-android"));
        let _ = fs::create_dir_all(&files_dir);

        let framework = fs::read_to_string(files_dir.join("framework.txt"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| {
                matches!(s.as_str(), "solid" | "uikit")
                    || (cfg!(feature = "spidermonkey") && s == "foundation")
            })
            .unwrap_or_else(|| if cfg!(feature = "spidermonkey") { "foundation" } else { "solid" }.to_string());
        let use_tls = fs::read_to_string(files_dir.join("tls.txt"))
            .ok()
            .map(|s| s.trim() == "1")
            .unwrap_or(false);

        let data_dir = files_dir.join(format!("cavetto-dev-data-{framework}"));
        let listen = "127.0.0.1:8787".to_string();
        let token = "local-dev-token".to_string();

        log_info(&format!(
            "CAVETTO_ANDROID_DEV_BOOT:framework={framework}:tls={use_tls}:data_dir={}",
            data_dir.display()
        ));

        cavetto_gpui_android_backend::set_android_app(app);

        let init = start_dev_host(
            BundleSource::EmbeddedFramework {
                framework: framework.clone(),
            },
            framework.clone(),
            "debug".into(),
            listen.clone(),
            use_tls,
            data_dir,
            token,
            None,
        )
        .expect("start_dev_host on Android");

        let scheme = if use_tls { "https" } else { "http" };
        log_info(&format!(
            "CAVETTO_DEV_HOST_READY:{}",
            serde_json::json!({
                "endpoint": format!("{scheme}://{listen}"),
                "framework": framework,
                "os": "android",
                "arch": std::env::consts::ARCH,
                "gpui_backend": "official-zed-v1.30.2-gpui_android",
            })
        ));

        let _lifetime = init.lifetime;
        gpui_platform::application().run(move |cx: &mut App| {
            let shared_w = init.shared.clone();
            let js_tx_w = init.js_tx.clone();
            let wake_rx_w = init.wake_rx.clone();
            let _ = cx
                .open_window(WindowOptions::default(), move |window, cx| {
                    cx.new(|cx: &mut Context<RootHostView>| {
                        RootHostView::new(shared_w, js_tx_w, wake_rx_w, window, cx)
                    })
                })
                .expect("open official cavetto_gpui_android_backend dev host window");
            log_info("CAVETTO_ANDROID_DEV_WINDOW_OPENED");
        });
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
