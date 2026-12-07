//! `cavetto-dev-host`: Live Agent-Native GPUI + Hermes Development Runtime Host (Desktop).

use clap::Parser;
use gpui::{prelude::*, px, size, App, WindowBounds, WindowOptions};
use cavetto_dev_host::{start_dev_host, BundleSource, RootHostView};
use std::path::PathBuf;

#[derive(Parser, Clone)]
#[command(name = "cavetto-dev-host", about = "Cavetto Dev Host (GPUI + Hermes)")]
struct Args {
    /// Path to JS bundle (.js) or precompiled Hermes bytecode (.hbc)
    #[arg(long, default_value = "dist/settings-solid.debug.js")]
    bundle: PathBuf,
    /// Framework identifier ("solid", "svelte", "vue", "react")
    #[arg(long, default_value = "solid")]
    framework: String,
    /// Build profile ("debug", "dev", "release")
    #[arg(long, default_value = "debug")]
    profile: String,
    /// Bind address for /runtime/v1/rpc & /mcp
    #[arg(long, default_value = "127.0.0.1:8787")]
    listen: String,
    /// Enable RD3 loopback self-signed HTTPS TLS
    #[arg(long, default_value_t = false)]
    tls: bool,
    /// Directory for SQLite evidence database & content-addressed artifacts
    #[arg(long)]
    data_dir: Option<PathBuf>,
    /// Bearer token for owner/controller/local dev access
    #[arg(long, env = "CAVETTO_DEV_RUNTIME_TOKEN", default_value = "local-dev-token")]
    token: String,
    /// Window width in logical pixels
    #[arg(long, default_value_t = 960.0)]
    width: f32,
    /// Window height in logical pixels
    #[arg(long, default_value_t = 680.0)]
    height: f32,
    /// Optional explicit path for RuntimeReadyDescriptor JSON
    #[arg(long)]
    ready_file: Option<PathBuf>,
}

fn main() {
    let args = Args::parse();
    let data_dir = args.data_dir.clone().unwrap_or_else(|| {
        std::env::temp_dir().join(format!("cavetto-dev-host-{}", std::process::id()))
    });

    let init = start_dev_host(
        BundleSource::FilePath {
            path: args.bundle.clone(),
            profile: args.profile.clone(),
        },
        args.framework.clone(),
        args.profile.clone(),
        args.listen.clone(),
        args.tls,
        data_dir,
        args.token.clone(),
        args.ready_file.clone(),
    )
    .expect("start_dev_host");

    let win_w = args.width;
    let win_h = args.height;
    #[cfg(target_os = "linux")]
    let app = if std::env::var_os("DISPLAY").is_some() {
        gpui_platform::linux(gpui::WindowingModes::X11)
    } else {
        gpui_platform::application()
    };
    #[cfg(not(target_os = "linux"))]
    let app = gpui_platform::application();
    app.run(move |cx: &mut App| {
        let displays = cx.displays();
        eprintln!("cavetto-dev-host: displays={}", displays.len());
        let bounds = gpui::Bounds {
            origin: gpui::point(px(0.0), px(0.0)),
            size: size(px(win_w), px(win_h)),
        };
        let shared_w = init.shared.clone();
        let js_tx_w = init.js_tx.clone();
        let wake_rx_w = init.wake_rx.clone();
        let wh = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    show: true,
                    focus: true,
                    ..Default::default()
                },
                move |_, cx| cx.new(|cx| RootHostView::new(shared_w, js_tx_w, wake_rx_w, cx)),
            )
            .expect("open GPUI window");
        let _ = wh.update(cx, |_, window, _| {
            window.set_window_title("cavetto-dev-host");
            eprintln!("cavetto-dev-host: opened window bounds={:?}", window.bounds());
        });
    });
}
