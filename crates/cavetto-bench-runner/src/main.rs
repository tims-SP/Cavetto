//! Spec: docs/specs/devtools-and-ci-runbook.md (CON-BENCHMARK-MATRIX, CTR-MATRIX-SPEC-V1, CTR-BROWSER-BENCH-V1)
//! `cavetto-bench-runner`: Pure standalone Release benchmark executable (1 framework per binary).

use clap::Parser;
use gpui::{prelude::*, App, WindowOptions};
#[cfg(not(target_os = "ios"))]
use gpui::{px, size, WindowBounds};
use cavetto_bench_core::{start_bench_session, BenchHostView};
#[cfg(not(target_os = "ios"))]
use cavetto_bench_core::BENCH_FRAMEWORK;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "cavetto-bench-runner")]
struct Args {
    /// Optional external JS bundle override path (defaults to compile-time embedded single framework bundle)
    #[arg(long, alias = "hbc")]
    bundle: Option<PathBuf>,
    /// Output JSON path
    #[arg(long)]
    out: Option<PathBuf>,
    /// Hold window open (ms) after completion for optional OS screenshot check
    #[arg(long, env = "CAVETTO_BENCH_HOLD_MS", default_value_t = 0)]
    hold_ms: u64,
    #[arg(long, default_value_t = 1280.0)]
    width: f32,
    #[arg(long, default_value_t = 800.0)]
    height: f32,
}

fn backend_label() -> &'static str {
    if cfg!(target_os = "linux") {
        "zed-v1.30.2-gpui_linux"
    } else if cfg!(target_os = "macos") {
        "zed-v1.30.2-gpui_macos"
    } else if cfg!(target_os = "windows") {
        "zed-v1.30.2-gpui_windows"
    } else if cfg!(target_os = "ios") {
        "official-zed-gpui_ios-v1.30.2"
    } else {
        "zed-v1.30.2-gpui"
    }
}

fn main() {
    let process_start = Instant::now();
    let args = Args::parse();

    #[cfg(target_os = "ios")]
    let hold_ms = if args.hold_ms == 0
        && args.out.is_none()
        && std::env::var_os("CAVETTO_BENCH_HOLD_MS").is_none()
    {
        u64::MAX
    } else {
        args.hold_ms
    };
    #[cfg(not(target_os = "ios"))]
    let hold_ms = args.hold_ms;

    let session = start_bench_session(
        process_start,
        args.bundle,
        args.out,
        hold_ms,
        backend_label(),
        Arc::new(|json_line| {
            println!("CAVETTO_PERF_RESULT:{json_line}");
            let _ = std::io::Write::flush(&mut std::io::stdout());
        }),
    )
    .expect("start_bench_session");

    #[cfg(not(target_os = "ios"))]
    let win_w = args.width;
    #[cfg(not(target_os = "ios"))]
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
        let shared_w = session.shared.clone();
        let js_tx_w = session.js_tx.clone();
        let wake_rx_w = session.wake_rx.clone();
        #[cfg(target_os = "ios")]
        let opts = WindowOptions::default();
        #[cfg(not(target_os = "ios"))]
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui::Bounds {
                origin: gpui::point(px(0.0), px(0.0)),
                size: size(px(win_w), px(win_h)),
            })),
            show: true,
            focus: true,
            ..Default::default()
        };
        let wh = cx
            .open_window(opts, move |_, cx| {
                cx.new(|cx| BenchHostView::new(shared_w, js_tx_w, wake_rx_w, cx))
            })
            .expect("open GPUI benchmark window");
        #[cfg(not(target_os = "ios"))]
        let _ = wh.update(cx, |_, window, _| {
            window.set_window_title(&format!("cavetto-bench-{BENCH_FRAMEWORK}"));
        });
        #[cfg(target_os = "ios")]
        let _ = wh;
    });
}
