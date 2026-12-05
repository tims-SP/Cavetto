//! `gpui-ios-dev-app`: Official Zed `gpui_ios` (v1.30.2) + `gpui-framework-host`
//! + `AgentRuntimeCore` + `SqliteEvidenceStore` (`MobileSandboxSqlite`) live iOS Simulator runtime.

#[cfg(target_os = "ios")]
fn ios_main() {
    use gpui::{prelude::*, App, Context, WindowOptions};
    use gpui_dev_app::{start_dev_host, BundleSource, RootHostView};
    use std::path::PathBuf;

    let framework = std::env::var("GPUI_FRAMEWORK").unwrap_or_else(|_| "solid".into());
    let listen = std::env::var("GPUI_LISTEN").unwrap_or_else(|_| "127.0.0.1:8787".into());
    let token = std::env::var("GPUI_RUNTIME_TOKEN").unwrap_or_else(|_| "local-dev-token".into());
    let use_tls = std::env::var("GPUI_TLS").ok().as_deref() == Some("1");
    let data_dir = std::env::var_os("GPUI_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            home.join("Documents").join(format!("gpui-dev-ios-{framework}"))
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
    )
    .expect("start_dev_host on iOS");

    gpui_platform::application().run(move |cx: &mut App| {
        gpui_ios::ios::set_status_bar_style(gpui_ios::StatusBarContentStyle::Dark);
        let shared_w = init.shared.clone();
        let js_tx_w = init.js_tx.clone();
        let wake_rx_w = init.wake_rx.clone();
        let _ = cx
            .open_window(WindowOptions::default(), move |_, cx| {
                cx.new(|cx: &mut Context<RootHostView>| {
                    RootHostView::new(shared_w, js_tx_w, wake_rx_w, cx)
                })
            })
            .expect("open official gpui_ios dev host window");
        cx.activate(true);
    });
}

fn main() {
    #[cfg(target_os = "ios")]
    ios_main();
}
