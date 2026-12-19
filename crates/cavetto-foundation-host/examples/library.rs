//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
//! Platform bring-up without a window. Pass a directory containing the Foundation
//! release bundles and their manifests. No rendering or OS input is asserted.
use cavetto_spidermonkey::Runtime;
use cavetto_foundation_host::{Sources, Workspace};
use cavetto_scene_mutation::contract::HostEvent;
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

fn main() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let feed = dir.path().join("welcome.xml");
    std::fs::write(
        &feed,
        include_bytes!("../../../apps/foundation/welcome.xml"),
    )
    .map_err(|e| e.to_string())?;
    let dist = std::env::args().nth(1).unwrap_or_else(|| "dist".into());
    let root = dir.path().join("library");
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let mut core = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    println!(
        "{} {} {} headless",
        std::env::consts::OS,
        std::env::consts::ARCH,
        core.engine_version()
    );
    let sources = || Sources::load(Path::new(&dist), "release", &feed);
    let mut app = Workspace::start(&mut core, sources()?, root.clone())?;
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
    let mut restored = Workspace::start(&mut core, sources()?, root)?;
    assert_ne!(restored.shell(), old_shell);
    assert!(core
        .message(old_shell, &serde_json::json!({"type":"drain"}))
        .is_err());
    press(&mut restored, &mut core, "nav-board")?;
    assert!(restored.scene().find_by_public_id("board-title").is_some());
    restored.close(&mut core);
    println!("FOUNDATION_HEADLESS_PASS {result}");
    Ok(())
}
