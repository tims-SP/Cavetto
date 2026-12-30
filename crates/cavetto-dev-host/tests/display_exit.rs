//! The native launcher must release its live JS worker before process shutdown.
#![cfg(all(target_os = "linux", feature = "spidermonkey"))]

use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::process::Command;
use std::time::{Duration, Instant};

fn assert_startup_failure(args: &[&str], diagnostics: &[&str]) {
    let root = std::env::temp_dir().join(format!("cavetto-exit-{}", uuid::Uuid::new_v4()));
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    let source = r#"cavettoEmit(JSON.stringify([["create",1,"fragment","",""]]));"#;
    let manifest = serde_json::json!({
        "artifact_id": "display:release",
        "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
    });
    fs::write(root.join("app.js"), source).unwrap();
    fs::write(root.join("app.js.manifest.json"), manifest.to_string()).unwrap();

    // Never inherit a real compositor socket, X server or control session.
    let log = root.join("stderr");
    let mut command = Command::new(env!("CARGO_BIN_EXE_cavetto-dev-host"));
    command.env_clear();
    if let Some(path) = std::env::var_os("LD_LIBRARY_PATH") {
        command.env("LD_LIBRARY_PATH", path);
    }
    let mut child = command
        .current_dir(&root)
        .env("HOME", &root)
        .env("TMPDIR", &root)
        .env("XDG_RUNTIME_DIR", &root)
        .env("WAYLAND_DISPLAY", "missing-private-socket")
        .env("DISPLAY", ":cavetto-missing")
        .args([
            "--bundle",
            "app.js",
            "--profile",
            "release",
            "--data-dir",
            "data",
        ])
        .args(args)
        .stderr(fs::File::create(&log).unwrap())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            break child.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let stderr = fs::read_to_string(log).unwrap();
    fs::remove_dir_all(root).unwrap();
    for diagnostic in diagnostics {
        assert!(stderr.contains(diagnostic), "{stderr}");
    }
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[test]
fn unavailable_displays_exit_cleanly() {
    assert_startup_failure(&[], &["Cannot open Cavetto window:", "Wayland", "X11"]);
}

#[cfg(feature = "control-server")]
#[test]
fn invalid_control_address_exits_cleanly() {
    // Address parsing fails before any listener can be opened.
    assert_startup_failure(
        &["--listen", "invalid"],
        &["Cannot attach control server:", "--listen"],
    );
}
