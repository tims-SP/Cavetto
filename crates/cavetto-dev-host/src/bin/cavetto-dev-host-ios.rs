//! `cavetto-dev-host-ios`: Official Zed `gpui_ios` (v1.30.2) + `cavetto-gpui-host-renderer`
//! + `DevRuntimeCore` + `SqliteEvidenceStore` (`MobileSandboxSqlite`) live iOS Simulator runtime.

#[cfg(target_os = "ios")]
fn ios_main() {
    use cavetto_dev_host::{start_dev_host, BundleSource};
    use cavetto_gpui_host_renderer::GpuiUiBackend;
    use cavetto_scene_mutation::ui_backend::UiWindowSpec;
    use std::path::PathBuf;
    use std::sync::Arc;

    let framework = std::env::var("CAVETTO_FRAMEWORK").unwrap_or_else(|_| if cfg!(feature = "spidermonkey") { "foundation" } else { "solid" }.into());
    let listen = std::env::var("CAVETTO_LISTEN").unwrap_or_else(|_| "127.0.0.1:8787".into());
    let token = std::env::var("CAVETTO_DEV_RUNTIME_TOKEN").unwrap_or_else(|_| "local-dev-token".into());
    let use_tls = std::env::var("CAVETTO_TLS").ok().as_deref() == Some("1");
    let data_dir = std::env::var_os("CAVETTO_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            home.join("Documents").join(format!("cavetto-dev-host-ios-{framework}"))
        });

    let init = start_dev_host(
        BundleSource::EmbeddedFramework {
            framework: framework.clone(),
        },
        framework.clone(),
        "debug".into(),
        listen,
        use_tls,
        data_dir,
        token,
        None,
        Arc::new(GpuiUiBackend::new()),
    )
    .expect("start_dev_host on iOS");

    let _lifetime = init.lifetime;
    init.ui_backend
        .run_window(
            UiWindowSpec {
                title: "cavetto-dev-host-ios".to_string(),
                width_px: 390.0,
                height_px: 844.0,
                status_bar_dark: true,
            },
            init.shared,
            Arc::new(init.js_tx),
            init.wake_rx,
        )
        .expect("run official gpui_ios dev host window");
}

fn main() {
    #[cfg(target_os = "ios")]
    ios_main();
}
