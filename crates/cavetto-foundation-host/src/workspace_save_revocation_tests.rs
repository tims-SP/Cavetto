use super::*;
use crate::{permissions::dashboard_sources, Bundle, Sources, BOARD};
use cavetto_core::exchange::Operation;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::Path,
    time::{Duration, Instant},
};

const ORIGINAL: &[u8] = b"One source\n\nOriginal article text.\n";

fn sources() -> Result<Sources, String> {
    let root = PathBuf::from(std::env::var("CAVETTO_TEST_142_DIST").map_err(|e| e.to_string())?);
    let mut sources = dashboard_sources();
    for (index, name) in [
        (SHELL, "shell"),
        (HOME, "home"),
        (READER, "feed-reader"),
        (BOARD, "staging-board"),
        (FILES, "file-manager"),
    ] {
        let manifest = fs::read_to_string(root.join(format!("{name}.debug.js.manifest.json")))
            .map_err(|e| e.to_string())?;
        let script = fs::read_to_string(root.join(format!("{name}.debug.js")))
            .map_err(|e| e.to_string())?;
        sources.bundles[index] = Bundle::from_trusted_manifest(&manifest, script)?;
    }
    sources.articles = storage::parse_feed(
        r#"<rss><channel><title>Isolated</title><item><guid>article-142</guid>
        <title>One source</title><description>Original article text.</description></item>
        </channel></rss>"#,
    )?;
    assert_eq!(sources.articles[0].bytes, ORIGINAL);
    Ok(sources)
}

fn event(app: &Workspace, id: &str, kind: &str, value: Value) -> Result<HostEvent, String> {
    let scene = app.scene();
    let node = scene.find_by_public_id(id).ok_or_else(|| {
        let ids: Vec<_> = scene
            .nodes()
            .values()
            .filter_map(|node| node.attrs.get("id").and_then(Value::as_str))
            .collect();
        format!("missing {id} (active {}, {} articles, controls {ids:?})", app.active, app.articles.len())
    })?;
    serde_json::from_value(json!({
        "event_id": 1, "event_type": kind, "target_node_id": node, "public_id": id,
        "window_id": "test", "scene_revision": scene.revision(), "phase": "target",
        "value": value, "pointer_capture": false, "sequence": 1, "timestamp_monotonic_ns": 0
    })).map_err(|e| e.to_string())
}

fn click(app: &mut Workspace, runtime: &mut Runtime, id: &str) -> Result<(), String> {
    app.dispatch(runtime, &[event(app, id, "click", Value::Null)?])
}

fn revoke(app: &mut Workspace, runtime: &mut Runtime, link: &str) -> Result<(), String> {
    click(app, runtime, "nav-apps")?;
    click(app, runtime, &format!("provider-{link}-revoke"))?;
    let Some(DesktopRequest::ProviderAccess(request)) = app.take_desktop_request() else {
        return Err(format!("missing trusted {link} revocation"));
    };
    // Same native receiver used after Desktop authenticates its window input.
    app.apply_provider_access(runtime, request)?;
    assert_eq!(app.status, "Access revoked. Previously saved copies are unchanged.");
    Ok(())
}

fn start(profile: &Path) -> Result<(Workspace, Runtime), String> {
    let mut runtime = Runtime::new(profile.join("vm"), Duration::from_secs(10))?;
    let mut app = Workspace::start(&mut runtime, sources()?, profile.join("home"))?;
    app.set_desktop_context(
        &mut runtime,
        DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            ..DesktopContext::default()
        },
    )?;
    if app.scene().find_by_public_id("collect").is_none() {
        click(&mut app, &mut runtime, "nav-reader")?;
    }
    if app.scene().find_by_public_id("article-open-first").is_some() {
        click(&mut app, &mut runtime, "article-open-first")?;
    }
    click(&mut app, &mut runtime, "collect")?;
    if app.scene().find_by_public_id("board-edit").is_none() {
        click(&mut app, &mut runtime, "nav-board")?;
    }
    Ok((app, runtime))
}

fn files_in(path: &Path) -> std::io::Result<BTreeMap<PathBuf, Vec<u8>>> {
    let mut result = BTreeMap::new();
    for file in fs::read_dir(path)? {
        let file = file?;
        if file.file_type()?.is_file() {
            result.insert(file.path(), fs::read(file.path())?);
        }
    }
    Ok(result)
}

#[test]
#[ignore = "requires exact-base Foundation product bundles"]
fn files_public_save_respects_lock_and_rejects_revoked_offer_before_admission() -> Result<(), String> {
    for revoke_before_confirmation in [false, true] {
        let profile = tempfile::tempdir().unwrap();
        let (mut app, mut runtime) = start(profile.path())?;
        let home = profile.path().join("home");
        let destination = home.join("Archive");
        fs::create_dir_all(&destination).unwrap();
        fs::write(destination.join("existing.txt"), b"leave this file alone").unwrap();
        let guard = File::create(home.join(".save.lock")).unwrap();
        guard.lock().unwrap();
        let existing = files_in(&destination).unwrap();
        let caller = app.apps[&BOARD].subject.clone();
        let provider = app.save_provider()?;
        let state = app.core.data_dir(&provider)?;
        let tasks = app.core.spaces().system_root.join("tasks");
        let task_bytes = files_in(&tasks).unwrap();
        let history = app.core.tasks().history(&provider)?;
        assert!(history.is_empty());

        click(&mut app, &mut runtime, "save-as")?;
        assert!(app.picker.is_some());
        let original = event(&app, "save-archive", "click", Value::Null)?;
        if revoke_before_confirmation {
            revoke(&mut app, &mut runtime, "save")?;
            assert!(!app.core.exchange().has_grant(&caller, &provider, Operation::Save, 1));
            assert!(app.picker.is_none());
            assert_eq!(
                app.dispatch(&mut runtime, &[original]),
                Err("stale composed scene revision".into()),
            );
            drop(guard);
            app.poll(&mut runtime)?;
            assert!(app.active_task.is_none());
            assert!(matches!(app.receipt, Some(Receipt::Cancelled)));
            click(&mut app, &mut runtime, "nav-home")?;
            click(&mut app, &mut runtime, "nav-board")?;
            let save = app.scene().find_by_public_id("save-as").ok_or("missing Board save control")?;
            assert_eq!(
                app.scene()
                    .node(save)
                    .and_then(|node| node.attrs.get("disabled"))
                    .and_then(Value::as_bool),
                Some(true),
            );
            assert_eq!(app.core.tasks().history(&provider)?, history);
            assert_eq!(files_in(&tasks).unwrap(), task_bytes);
            assert_eq!(files_in(&destination).unwrap(), existing);
            assert!(!state.join("last-save.json").exists());
        } else {
            app.dispatch(&mut runtime, &[original])?;
            let (task, file) = app.active_task.clone().ok_or("missing original Workspace task")?;
            let waiting = app.core.tasks().snapshot(&provider, &task)?;
            assert_eq!((waiting.status, waiting.completed), (Status::Running, 0));
            assert!(!state.join("last-save.json").exists());
            assert_eq!(files_in(&destination).unwrap(), existing);
            drop(guard);
            let deadline = Instant::now() + Duration::from_secs(5);
            while app.active_task.is_some() {
                app.poll(&mut runtime)?;
                assert!(Instant::now() < deadline, "save did not finish after releasing lock");
                std::thread::sleep(Duration::from_millis(10));
            }
            let history = app.core.tasks().history(&provider)?;
            assert_eq!(history.len(), 1);
            assert_eq!(history[0].id, task);
            assert!(matches!(history[0].status, Status::Succeeded(_)));
            assert!(matches!(&app.receipt, Some(Receipt::Saved { file: saved, .. }) if saved == &file));
            assert_eq!(fs::read(home.join(&file)).unwrap(), ORIGINAL);
            let mut expected = existing;
            expected.insert(home.join(file), ORIGINAL.to_vec());
            assert_eq!(files_in(&destination).unwrap(), expected);
        }
        app.close(&mut runtime);
    }
    Ok(())
}

#[test]
#[ignore = "requires exact-base Foundation product bundles"]
fn board_editor_public_save_rejects_its_own_source_revocation() -> Result<(), String> {
    for revoke_before_save in [false, true] {
        let profile = tempfile::tempdir().unwrap();
        let (mut app, mut runtime) = start(profile.path())?;
        click(&mut app, &mut runtime, "board-edit")?;
        let original = app.articles[0].clone();
        let reader = app.apps[&READER].subject.clone();
        let board = app.apps[&BOARD].subject.clone();
        let files = app.apps[&FILES].subject.clone();
        let directory = app.core.data_dir(&board)?;
        let path = directory.join(format!("article-edit-{}.json", original.id));
        let tasks = app.core.spaces().system_root.join("tasks");
        let task_bytes = files_in(&tasks).unwrap();
        let history = app.core.tasks().history(&files)?;
        let lease = app.core.exchange().collect(
            &reader, &board, &app.resources[0], Duration::from_secs(30),
        )?;
        assert_eq!(app.core.exchange().read(&board, &lease)?, ORIGINAL);

        let input = event(&app, "board-edit-text", "input", json!("Initial persisted draft"))?;
        app.dispatch(&mut runtime, &[input])?;
        click(&mut app, &mut runtime, "board-edit-save")?;
        let saved = fs::read(&path).unwrap();
        let prior: Value = serde_json::from_slice(&saved).unwrap();
        assert_eq!(prior["text"], "Initial persisted draft");
        let input = event(&app, "board-edit-text", "input", json!("Next draft"))?;
        app.dispatch(&mut runtime, &[input])?;
        let original_save = event(&app, "board-edit-save", "click", Value::Null)?;

        if revoke_before_save {
            revoke(&mut app, &mut runtime, "collect")?;
            assert!(!app.core.exchange().has_grant(&reader, &board, Operation::Collect, 1));
            assert!(app.core.exchange().read(&board, &lease).is_err());
            assert_eq!(
                app.dispatch(&mut runtime, &[original_save]),
                Err("stale composed scene revision".into()),
            );
            assert_eq!(fs::read(&path).unwrap(), saved);
            assert!(app.article_edit_payload().is_none());
        } else {
            app.dispatch(&mut runtime, &[original_save])?;
            let row = app.article_edit_payload().unwrap()["document"].clone();
            assert_eq!(row["result"], json!({"request":2,"status":"saved"}));
            let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(saved["text"], "Next draft");
            assert_ne!(saved["revision"], prior["revision"]);
            assert_eq!(saved["revision"], row["revision"]);
            assert_eq!(app.core.exchange().read(&board, &lease)?, ORIGINAL);
        }
        assert_eq!(app.articles[0].id, original.id);
        assert_eq!(app.articles[0].body, original.body);
        assert!(storage::files(&app.root).unwrap().is_empty());
        assert_eq!(app.core.tasks().history(&files)?, history);
        assert_eq!(files_in(&tasks).unwrap(), task_bytes);
        app.close(&mut runtime);
    }
    Ok(())
}
