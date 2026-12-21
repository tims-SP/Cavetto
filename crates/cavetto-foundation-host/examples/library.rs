//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
//! Exercise eight real release providers and a fresh OS process using one
//! isolated profile. This verifies Host events, not window painting or OS input.
use cavetto_foundation_host::{Sources, Workspace};
use cavetto_scene_mutation::contract::HostEvent;
use cavetto_spidermonkey::Runtime;
use std::{
    path::Path,
    time::{Duration, Instant},
};

fn click(app: &Workspace, id: &str) -> Result<HostEvent, String> {
    let scene = app.scene();
    let node = scene
        .find_by_public_id(id)
        .ok_or_else(|| format!("missing {id}"))?;
    Ok(HostEvent {
        event_id: scene.revision(),
        event_type: "click".into(),
        target_node_id: node,
        origin_node_id: None,
        public_id: Some(id.into()),
        window_id: "headless".into(),
        scene_revision: scene.revision(),
        frame_id: None,
        phase: Default::default(),
        point: None,
        key: None,
        modifiers: None,
        text: None,
        value: None,
        checked: None,
        input_epoch: None,
        scroll_delta: None,
        scroll_offset: None,
        pointer_capture: false,
        sequence: scene.revision(),
        timestamp_monotonic_ns: 0,
    })
}

fn receipt(app: &Workspace) -> Result<serde_json::Value, String> {
    let scene = app.scene();
    let receipt = scene
        .find_by_public_id("file-receipt")
        .and_then(|id| scene.node(id))
        .and_then(|node| node.attrs.get("value"))
        .and_then(|value| value.as_str())
        .ok_or("missing receipt")?;
    serde_json::from_str(receipt).map_err(|e| e.to_string())
}

fn press(app: &mut Workspace, core: &mut Runtime, id: &str) -> Result<(), String> {
    let event = click(app, id)?;
    app.dispatch(core, &[event])
}

fn text(app: &Workspace, name: &str) -> Result<String, String> {
    let scene = app.scene();
    let id = scene
        .find_by_public_id(name)
        .ok_or_else(|| format!("missing {name}"))?;
    Ok(scene.text_content(id))
}

fn check_home_count(label: &str, count: usize) {
    // A layout name may follow the count, including after restart.
    let summary = label.split(" · ").next().unwrap_or_default();
    assert_eq!(summary, format!("{count} of {count} visible"));
}

fn recheck(dist: &Path, profile: &Path, digest: &str) -> Result<(), String> {
    let spaces = Workspace::native_spaces(profile.join("library"), profile.join("system"))?;
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let sources = Sources::load(dist, "release", &profile.join("welcome.xml"))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, sources, spaces)?;
    check_home_count(&text(&app, "home-count")?, 3);
    assert_eq!(text(&app, "board-title")?, "Save a story for later");
    press(&mut app, &mut runtime, "nav-settings")?;
    assert_eq!(text(&app, "appearance-summary")?, "Light theme");
    press(&mut app, &mut runtime, "nav-activity")?;
    assert!(text(&app, "workspace-activity")?.contains("Saved"));
    press(&mut app, &mut runtime, "activity-open-files")?;
    let result = receipt(&app)?;
    assert_eq!(result["status"], "saved");
    assert_eq!(result["sha256"], digest);
    press(&mut app, &mut runtime, "file-receipt-toggle")?;
    assert_eq!(text(&app, "file-digest")?.replace(' ', ""), digest);
    app.close(&mut runtime);
    println!("FOUNDATION_RESTART_PASS");
    Ok(())
}

fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let dist = args.next().unwrap_or_else(|| "dist".into());
    let dist = Path::new(&dist);
    if args.next().as_deref() == Some(std::ffi::OsStr::new("--verify-restart")) {
        let profile = args.next().ok_or("missing test profile")?;
        let digest = args.next().ok_or("missing expected digest")?;
        return recheck(
            dist,
            Path::new(&profile),
            digest.to_str().ok_or("invalid digest")?,
        );
    }
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let feed = dir.path().join("welcome.xml");
    std::fs::write(
        &feed,
        include_bytes!("../../../apps/foundation/welcome.xml"),
    )
    .map_err(|e| e.to_string())?;
    let root = dir.path().join("library");
    let spaces = Workspace::native_spaces(root.clone(), dir.path().join("system"))?;
    let mut core = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    println!(
        "{} {} {} headless",
        std::env::consts::OS,
        std::env::consts::ARCH,
        core.engine_version()
    );
    let sources = || Sources::load(dist, "release", &feed);
    let mut app = Workspace::start_with_spaces(&mut core, sources()?, spaces.clone())?;
    assert!(app.scene().find_by_public_id("board").is_some());
    check_home_count(&text(&app, "home-count")?, 2);
    press(&mut app, &mut core, "home-edit")?;
    press(&mut app, &mut core, "home-add-news")?;
    press(&mut app, &mut core, "home-edit")?;
    check_home_count(&text(&app, "home-count")?, 3);
    let hidden = click(&app, "nav-reader")?;
    press(&mut app, &mut core, "nav-apps")?;
    assert!(app.scene().find_by_public_id("board").is_none());
    assert!(app.scene().find_by_public_id("home").is_none());
    assert!(app
        .scene()
        .find_by_public_id("apps-manager-unavailable")
        .is_some());
    assert!(app.dispatch(&mut core, &[hidden]).is_err());
    press(&mut app, &mut core, "nav-control")?;
    assert!(text(&app, "control-runtime")?.contains(&core.engine_version()));
    press(&mut app, &mut core, "nav-settings")?;
    press(&mut app, &mut core, "theme-light")?;
    assert_eq!(text(&app, "appearance-summary")?, "Light theme");
    press(&mut app, &mut core, "nav-home")?;
    press(&mut app, &mut core, "nav-reader")?;
    let collect = click(&app, "collect")?;
    let switch = click(&app, "skin-switch")?;
    let revision = app.scene().revision();
    assert!(app.dispatch(&mut core, &[collect.clone(), switch]).is_err());
    assert_eq!(app.scene().revision(), revision);
    assert!(!root.join("board.json").exists());
    app.dispatch(&mut core, std::slice::from_ref(&collect))?;
    assert!(app.dispatch(&mut core, &[collect]).is_err());
    let old = click(&app, "save-as")?;
    press(&mut app, &mut core, "skin-switch")?;
    assert!(app.dispatch(&mut core, &[old]).is_err());

    // Abandon a picker by navigating away. The old confirmation must fail
    // both while Files is hidden and when its next picker is mounted.
    press(&mut app, &mut core, "save-as")?;
    let old_confirm = click(&app, "save-documents")?;
    press(&mut app, &mut core, "nav-reader")?;
    assert!(app
        .dispatch(&mut core, std::slice::from_ref(&old_confirm))
        .is_err());
    press(&mut app, &mut core, "nav-files")?;
    assert_eq!(receipt(&app)?["status"], "cancelled");
    assert!(app.scene().find_by_public_id("save-documents").is_none());
    press(&mut app, &mut core, "nav-board")?;
    press(&mut app, &mut core, "save-as")?;
    assert!(app.dispatch(&mut core, &[old_confirm]).is_err());
    assert!(!app.saving());
    assert!(!root.join("last-save.json").exists());
    press(&mut app, &mut core, "save-cancel")?;
    press(&mut app, &mut core, "save-as")?;
    press(&mut app, &mut core, "save-documents")?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.saving() {
        if Instant::now() > deadline {
            return Err("save timed out".into());
        }
        app.poll(&mut core)?;
        std::thread::sleep(Duration::from_millis(10));
    }
    let result = receipt(&app)?;
    assert_eq!(result["status"], "saved");
    let saved = std::fs::read(root.join(result["file"].as_str().ok_or("missing file")?))
        .map_err(|e| e.to_string())?;
    use sha2::{Digest, Sha256};
    assert!(saved.starts_with(b"Save a story for later\n"));
    assert_eq!(result["sha256"], format!("{:x}", Sha256::digest(&saved)));
    let old_shell = app.shell();
    app.close(&mut core);
    let mut restored = Workspace::start_with_spaces(&mut core, sources()?, spaces)?;
    assert_ne!(restored.shell(), old_shell);
    assert!(core
        .message(old_shell, &serde_json::json!({"type":"drain"}))
        .is_err());
    press(&mut restored, &mut core, "nav-board")?;
    assert!(restored.scene().find_by_public_id("board-title").is_some());
    restored.close(&mut core);
    drop(core);
    // A second process cannot use any retained Scene, VM or in-memory receipt.
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let status = std::process::Command::new(executable)
        .arg(dist)
        .arg("--verify-restart")
        .arg(dir.path())
        .arg(result["sha256"].as_str().ok_or("missing digest")?)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("restart verification failed: {status}"));
    }
    println!("FOUNDATION_HEADLESS_PASS {result}");
    Ok(())
}
