//! A fresh process keeps DISPLAY changes out of parallel tests. The desktop
//! case always starts its own X server, even under cargo test --ignored.
use crate::{tests::make_runtime, RuntimeRequest};
use cavetto_capability_gateway::{AppGateway, GrantScope};
use serde_json::json;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn headless_clipboard_is_local_and_redacted() {
    isolated(false);
}

#[test]
#[ignore = "requires xvfb-run, xauth and xclip"]
fn x11_clipboard_exchanges_plain_text_with_another_process() {
    isolated(true);
}

fn isolated(desktop: bool) {
    const CHILD: &str = "CAVETTO_CLIPBOARD_TEST_HOME";
    if let Some(home) = std::env::var_os(CHILD) {
        if desktop {
            assert_eq!(
                std::env::var_os("XAUTHORITY").unwrap(),
                std::path::Path::new(&home).join("auth")
            );
            assert!(std::env::var_os("DISPLAY").is_some());
        } else {
            assert!(std::env::var_os("DISPLAY").is_none());
        }
        exercise(desktop);
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let mut child = Command::new("timeout");
    child
        .arg("25s")
        .env(CHILD, home.path())
        .env("HOME", home.path());
    for key in [
        "DISPLAY",
        "XAUTHORITY",
        "WAYLAND_DISPLAY",
        "WAYLAND_SOCKET",
        "XDG_RUNTIME_DIR",
    ] {
        child.env_remove(key);
    }
    if desktop {
        child
            .args(["xvfb-run", "-a", "-f"])
            .arg(home.path().join("auth"));
    }
    let status = child
        .arg(std::env::current_exe().unwrap())
        .args([
            "--include-ignored",
            "--exact",
            std::thread::current().name().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(status.success());
}

fn exercise(desktop: bool) {
    let (root, runtime) = make_runtime(true);
    let call = |lease_epoch, method: &str, params| {
        let response = runtime.handle_request(RuntimeRequest {
            request_id: String::new(),
            principal_id: "scratch".into(),
            lease_epoch,
            method: method.into(),
            params,
        });
        assert!(response["ok"] == true, "{method} failed");
        response["data"].clone()
    };
    let lease = call(None, "session.lease.acquire", json!({"role":"controller"}));
    let epoch = lease["lease_epoch"].as_u64().unwrap();
    let invoke = |method, params| call(Some(epoch), method, params);
    let providers = invoke("platform.providers", json!({}));
    let report = providers["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["feature"] == "clipboard")
        .unwrap();
    let implementation = if desktop {
        "x11-wayland-clipboard"
    } else {
        "cavetto-host-clipboard"
    };
    assert_eq!(report["support"]["implementation"], implementation);
    assert_eq!(
        report["availability"]["status"],
        if desktop {
            "available"
        } else {
            "temporarily_unavailable"
        }
    );
    invoke("capability.grant", json!({"capabilityId":"clipboard"}));
    let start = invoke(
        "record.start",
        json!({"appId":"scratch","artifactDigest":"scratch"}),
    );
    let outgoing = "  文本 🦀\r\nsecond line\n";
    let written = invoke(
        "capability.invoke",
        json!({"capabilityId":"clipboard","action":"write","args":{"text":outgoing}}),
    );
    assert_eq!(written["bytes"], outgoing.len());
    let app = AppGateway::open(&root.path().join("scratch"), "one").unwrap();
    app.grant("one", "clipboard", GrantScope::Session).unwrap();
    let read = || app.invoke("one", "clipboard", "read", &json!({})).unwrap();
    let expected = if desktop {
        let matches_selection = |expected: &str| {
            let copied = Command::new("xclip")
                .args(["-selection", "clipboard", "-out"])
                .output()
                .unwrap();
            copied.status.success() && copied.stdout == expected.as_bytes()
        };
        assert!(matches_selection(outgoing));
        assert!(read()["text"] == outgoing);
        let reply = "  外部 ❄\n\n";
        let mut writer = Command::new("xclip")
            .args(["-selection", "clipboard", "-in"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        writer
            .stdin
            .take()
            .unwrap()
            .write_all(reply.as_bytes())
            .unwrap();
        assert!(writer.wait().unwrap().success());
        // xclip forks to serve the selection. Its parent exiting does not
        // mean X11 has already transferred ownership to the child.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !matches_selection(reply) {
            assert!(
                std::time::Instant::now() < deadline,
                "external selection not ready"
            );
        }
        assert!(read()["text"] == reply);
        reply
    } else {
        assert_eq!(written["backend"], implementation);
        assert!(read()["text"] == "");
        outgoing
    };
    let pasted = invoke(
        "capability.invoke",
        json!({"capabilityId":"clipboard","action":"read"}),
    );
    assert!(pasted["text"] == expected);
    assert_eq!(
        invoke("record.stop", json!({}))["recording"]["completeness"],
        "partial"
    );
    let record = invoke(
        "record.inspect",
        json!({"recordingId":start["recording"]["recording_id"]}),
    );
    let entries = record["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    for (entry, action) in entries.iter().zip(["write", "read"]) {
        assert_eq!(entry["replay_policy"], "non_replayable");
        assert!(entry["payload"] == json!({"capabilityId":"clipboard","action":action}));
    }
}
