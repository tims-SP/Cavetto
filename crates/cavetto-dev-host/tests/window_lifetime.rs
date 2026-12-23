//! Spec: docs/specs/runtime-and-core.md (native owner shutdown).
#![cfg(all(unix, feature = "bundled-desktop"))]

#[path = "../src/bin/cavetto/window_lifetime.rs"]
mod window_lifetime;

use cavetto_dev_host::{start_host, BundleSource, JsCmd};
use cavetto_rune_host_renderer::RuneUiBackend;
use window_lifetime::WindowLifetime;

use std::{env, fs, process::Command, sync::Arc};

#[test]
fn quit_before_window_return() {
    const CHILD: &str = "CAVETTO_TEST_WINDOW_EXIT";
    if let Some(root) = env::var_os(CHILD) {
        let open = |name: &str| {
            start_host(
                BundleSource::Bundled { feed: None },
                "foundation".into(),
                "release".into(),
                &std::path::Path::new(&root).join(name),
                Arc::new(RuneUiBackend::for_application("io.github.tims_sp.Cavetto")),
            )
            .unwrap()
        };
        let first = open("first");
        let first_window = WindowLifetime::new(first.lifetime).unwrap();
        let second = open("second");
        let second_window = WindowLifetime::new(second.lifetime).unwrap();
        drop(first_window);
        assert!(first.js_tx.send(JsCmd::ControlAttached(false)).is_err());
        assert!(second.js_tx.send(JsCmd::ControlAttached(false)).is_ok());

        // Model AppKit terminating without returning from run_window.
        // The harness returns normally with the second window still open.
        static OPEN: std::sync::OnceLock<WindowLifetime> = std::sync::OnceLock::new();
        assert!(OPEN.set(second_window).is_ok());
        println!("second window live");
        return;
    }

    let root = env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", "quit_before_window_return", "--nocapture"])
        .env(CHILD, &root)
        .output()
        .unwrap();
    fs::remove_dir_all(root).unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("second window live"));
}
