//! Spec: docs/specs/runtime-and-core.md. A real signed single-app launch.
#![cfg(feature = "bundled-desktop")]

use anyhow::{ensure, Result};
use cavetto_core::{app, Core};
use cavetto_dev_host::{start_signed_host, JsCmd, UiEventSink};
use cavetto_scene_mutation::ui_backend::NullUiBackend;
use cavetto_spidermonkey::ExecutionPhase;
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

const ID: &str = "org.example.focus";
const SOURCE: &str = r#"
    let step = 0;
    const labels = ["Ready today", "First chapter", "Second chapter", "Third chapter"];
    cavettoEmit(JSON.stringify([
        ["create", 1, "fragment", "", ""], ["create", 2, "element", "button", ""],
        ["attr", 2, "id", "advance"], ["create", 3, "text", "", labels[0]],
        ["insert", 2, 3, null], ["insert", 1, 2, null], ["event", 2, "click", true]
    ]));
    globalThis.__cavettoDispatchEvent = events => {
        for (const event of events) {
            if (event.event_type === "click") {
                cavettoEmit(JSON.stringify([["text", 3, labels[++step]]]));
            }
        }
    };
"#;

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Fixture {
    fn new() -> Result<Self> {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&root)?;
        let fixture = Self(root);
        let dir = &fixture.0;
        let secret = dir.join("secret");
        let public = dir.join("publisher.pub");
        cavetto_install::foundation::generate_key(&secret, &public).map_err(anyhow::Error::msg)?;
        let digest = cavetto_install::sha256(SOURCE.as_bytes());
        let manifest = json!({
            "artifact_id":ID,"name":"Focus","version":1,"capabilities":[],
            "build_profile":"release","artifact_format":"source_js","framework":"solid",
            "artifact_digest":digest,"code_revision":format!("rev-{}",&digest[..12]),
            "sourcemap_file":null,"sourcemap_digest":null,"modules":[]
        });
        fs::write(dir.join("app.js"), SOURCE)?;
        fs::write(dir.join("app.js.manifest.json"), manifest.to_string())?;
        let path = dir.join("focus.cavetto");
        app::pack(dir, &secret, &path)?;
        Core::open_apps(&dir.join("profile"))?.import_app(&fs::read(path)?, &fs::read(public)?)?;
        Ok(fixture)
    }
}

#[test]
fn only_the_configured_signed_generation_can_change_its_turn_budget() -> Result<()> {
    for enabled in [false, true] {
        let fixture = Fixture::new()?;
        let mut policy = json!({
            "turn_ms":500, "gc_heap_bytes":33554432, "total_workers":1, "group_workers":1,
        });
        if enabled {
            policy["unfocused_turn_ms"] = json!(40);
        }
        let mut core = Core::open_apps(&fixture.0.join("profile"))?;
        let app = Arc::new(core.begin_trusted_app(ID)?);
        let host = start_signed_host(
            app,
            Some(policy.to_string().parse().map_err(anyhow::Error::msg)?),
            &fixture.0.join("host"),
            Arc::new(NullUiBackend),
        )
        .map_err(anyhow::Error::msg)?;
        let queue = &host.js_tx;
        let read = || -> Result<_> {
            let (reply, rx) = mpsc::channel();
            queue
                .send(JsCmd::ReadLifecycle {
                    generation: 1,
                    reply,
                })
                .map_err(anyhow::Error::msg)?;
            rx.recv_timeout(Duration::from_secs(5))?
                .map_err(anyhow::Error::msg)
        };
        let (target, original) = read()?;
        assert_eq!(original.turn_budget, Duration::from_millis(500));
        if !enabled {
            assert!(queue.window_focus_handler(1).is_none());
            queue
                .send(JsCmd::WindowFocus {
                    generation: 1,
                    focused: false,
                    requested_at: Instant::now(),
                })
                .map_err(anyhow::Error::msg)?;
            assert_eq!(read()?, (target, original));
            continue;
        }
        let report = queue.window_focus_handler(1).unwrap();
        let old = Instant::now() - Duration::from_secs(1);
        report(false, old - Duration::from_secs(30));
        assert_eq!(read()?, (target, original));
        report(false, Instant::now());
        let (same, paused) = read()?;
        assert_eq!(same, target);
        assert_eq!(paused.phase, ExecutionPhase::Background);
        assert_eq!(paused.turn_budget, Duration::from_millis(40));
        report(true, old);
        assert_eq!(read()?, (target, paused));
        queue.window_focus_handler(2).unwrap()(true, Instant::now());
        assert_eq!(read()?, (target, paused));
        report(true, Instant::now() + Duration::from_secs(60));
        assert_eq!(read()?, (target, paused));
        report(true, Instant::now());
        let (same, resumed) = read()?;
        assert_eq!(same, target);
        assert_eq!(resumed.phase, ExecutionPhase::Foreground);
        assert_eq!(resumed.phase_changes, 2);
        assert_eq!(resumed.turn_budget, original.turn_budget);
        ensure!(host.lifetime.signed_launch().unwrap().subject().is_live());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires Xvfb, xfwm4, XTEST and OCR"]
fn real_window_switches_preserve_the_installed_app() -> Result<()> {
    let fixture = Fixture::new()?;
    let profile = fixture.0.join("profile");
    let status = || -> Result<_> {
        Ok(Core::open_apps(&profile)?
            .install_status(ID)?
            .unwrap()
            .needs_confirmation)
    };
    assert!(status()?);
    let driver =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/e2e/run-linux-focus-budget.py");
    let result = std::process::Command::new("python3")
        .arg("-B")
        .arg(driver)
        .arg(env!("CARGO_BIN_EXE_cavetto"))
        .arg(&profile)
        .arg(ID)
        .status()?;
    ensure!(result.success(), "packaged focus test failed");
    assert!(!status()?);
    Ok(())
}
