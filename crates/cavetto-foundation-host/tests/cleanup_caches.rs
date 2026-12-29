//! FTR-ECO-002: drive release Files through the native workspace dispatch path.
#![cfg(target_os = "linux")]

use cavetto_core::storage::StorageSpaces;
use cavetto_foundation_host::{Sources, Workspace};
use cavetto_scene_mutation::contract::HostEvent;
use cavetto_spidermonkey::Runtime;
use serde_json::{json, Value};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, time::Duration};

fn click(app: &mut Workspace, vm: &mut Runtime, id: &str) -> Result<(), String> {
    let scene = app.scene();
    let node = scene.find_by_public_id(id).expect("mounted control");
    let mut event: HostEvent = serde_json::from_value(json!({
        "event_id":1, "event_type":"click", "target_node_id":node,
        "window_id":"test", "scene_revision":scene.revision(), "phase":"target",
        "pointer_capture":false, "sequence":1, "timestamp_monotonic_ns":0
    }))
    .unwrap();
    event.public_id = Some(id.into());
    app.dispatch(vm, &[event])
}

fn status(app: &Workspace) -> String {
    let scene = app.scene();
    scene.text_content(scene.find_by_public_id("shell-status").unwrap())
}

fn summary(app: &Workspace) -> Value {
    let scene = app.scene();
    let node = scene.find_by_public_id("storage-spaces-summary").unwrap();
    serde_json::from_str(scene.node(node).unwrap().attrs["value"].as_str().unwrap()).unwrap()
}

#[test]
#[ignore = "requires node tools/build.mjs --foundation and unprivileged Linux"]
fn failed_cleanup_republishes_remaining_storage_and_allows_retry() -> Result<(), String> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sources = Sources::load(
        &repo.join("dist"),
        "release",
        &repo.join("apps/foundation/welcome.xml"),
    )?;
    let temp = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(temp.path());
    let system = spaces.system_cache_dir();
    let home = spaces.home_root.join("keep.txt");
    let mut vm = Runtime::new(temp.path().join("vm"), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut vm, sources, spaces)?;
    let clean = "storage-cleanup-caches";
    click(&mut app, &mut vm, "nav-files")?;
    click(&mut app, &mut vm, clean)?;
    assert!(status(&app).starts_with("Cleaned "));

    fs::write(&home, b"keep").unwrap();
    let cached = app.core().app_cache_dir("images")?.join("thumbnail");
    fs::write(&cached, b"app").unwrap();
    fs::create_dir_all(&system).unwrap();
    let pending = system.join("private-cache-name");
    fs::write(&pending, b"pending").unwrap();
    let permissions = system.metadata().unwrap().permissions();
    fs::set_permissions(&system, fs::Permissions::from_mode(0o500)).unwrap();
    // First attempt removes app data from cache only. Second removes nothing.
    for _ in 0..2 {
        let revision = app.scene().revision();
        let error = click(&mut app, &mut vm, clean).unwrap_err();
        assert!(!cached.exists());
        assert_eq!(fs::read(&pending).unwrap(), b"pending");
        assert_eq!(fs::read(&home).unwrap(), b"keep");
        let message = status(&app);
        println!("cleanup feedback: {message}");
        assert!(!message.contains("Cleaned"));
        assert!(message.contains("incomplete") && message.contains("retry"));
        assert!(!message.contains("private-cache-name"));
        assert!(!error.contains(temp.path().to_str().unwrap()));
        assert!(app.scene().revision() > revision);
        assert_eq!(summary(&app), json!(app.core().storage_summary()?));
    }
    fs::set_permissions(&system, permissions).unwrap();
    click(&mut app, &mut vm, clean)?;
    assert!(status(&app).starts_with("Cleaned 7 B caches"));
    assert!(!pending.exists());
    assert_eq!(fs::read(&home).unwrap(), b"keep");
    assert_eq!(summary(&app), json!(app.core().storage_summary()?));
    app.close(&mut vm);
    Ok(())
}
