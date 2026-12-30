//! Spec: docs/specs/runtime-and-core.md (CON-EXCHANGE-LEASE, CON-FOUNDATION-SLICE)
use super::*;
use crate::{bundled_manifest, Operation, APPS, BOARD, FILES};

const OTHER: &str = "fixture-a";

fn registered(root: &Path) -> Result<Core, String> {
    let mut core = Core::open(root)?;
    let mut board = bundled_manifest(APPS[BOARD])?;
    let save = &mut board.dependencies[0];
    save.alternatives.push(save.provider.clone());
    save.provider = OTHER.into();
    let mut other = bundled_manifest(APPS[FILES])?;
    other.app = OTHER.into();
    for manifest in [board, other] {
        if core
            .install_status(&manifest.app)
            .map_err(|e| e.to_string())?
            .is_none()
        {
            let package = manifest.pack(b"fixture")?;
            core.import_package(&package, &sha256_hex(&package))?;
        }
    }
    core.activate(OTHER, |_| Ok(()))?;
    Ok(core)
}

#[test]
fn only_the_confirmed_receiver_can_queue_and_record_a_save() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let mut core = registered(root.path())?;
    let package = bundled_manifest(APPS[FILES])?.pack(b"files")?;
    core.import_package(&package, &sha256_hex(&package))?;
    let board = core.activate(APPS[BOARD], |_| Ok(()))?;
    let a = core.subject(OTHER)?;
    let b = core.activate(APPS[FILES], |_| Ok(()))?;
    assert_eq!(core.resolve_dependency(&board, Operation::Save, 1)?, a);
    let queue = |core: &mut Core, provider: &Subject| {
        let lease = core.hold_app_storage(&board, ()).unwrap();
        queue_save(
            core,
            &board,
            provider,
            lease,
            root.path(),
            Folder::Documents,
            ARTICLE.to_vec(),
        )
    };
    assert!(queue(&mut core, &b).is_err());
    core.exchange().grant(&board, &b, Operation::Save, 1)?;
    assert!(queue(&mut core, &a).is_err());
    let (task, file) = queue(&mut core, &b)?;
    core.tasks()
        .watch(&b, &task)?
        .wait(Duration::from_secs(10))?;
    assert_eq!(fs::read(root.path().join(&file)).unwrap(), ARTICLE);
    assert!(read_record(&core.data_dir(&a)?).unwrap().is_none());
    let record = read_record(&core.data_dir(&b)?).unwrap().unwrap();
    assert_eq!(record.file, file);
    assert!(matches!(
        reconcile(root.path(), record),
        Receipt::Saved { .. }
    ));
    core.exchange().revoke(&board, &b, Operation::Save, 1);
    assert!(queue(&mut core, &b).is_err());
    assert_eq!(core.tasks().history(&b)?.len(), 1);
    assert!(core.close(b.app()));
    assert!(queue(&mut core, &b).is_err());
    assert!(core.tasks().history(&a)?.is_empty());
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
#[test]
#[ignore = "requires integrated Apps selection and release Foundation bundles"]
fn reopen_and_revoke_selected_files_without_replay() -> Result<(), String> {
    use crate::{
        permissions::gesture, provider_access::Link, DesktopContext, DesktopRequest, Runtime,
        Sources, Workspace,
    };
    use std::process;

    const PROFILE: &str = "CAVETTO_TEST_SELECTED_FILES";
    const PHASE: &str = "CAVETTO_TEST_SELECTED_PHASE";
    let Some(profile) = std::env::var_os(PROFILE) else {
        let dir = tempfile::tempdir().unwrap();
        for phase in ["save", "revoke", "verify"] {
            let mut child = process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--ignored", "--nocapture"])
                .arg("save::tests::selected::reopen_and_revoke_selected_files_without_replay")
                .env(PROFILE, dir.path())
                .env(PHASE, phase)
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                if let Some(status) = child.try_wait().unwrap() {
                    assert!(status.success(), "{phase}");
                    break;
                }
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("Files timed out: {phase}");
                }
                thread::sleep(Duration::from_millis(15));
            }
        }
        return Ok(());
    };
    let phase = std::env::var(PHASE).unwrap();
    let root = Path::new(&profile).join("library");
    let core = registered(&root)?;
    let mut runtime = Runtime::new(profile.into(), Duration::from_secs(30))?;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sources = Sources::load(
        &repo.join("dist"),
        "release",
        &repo.join("apps/foundation/welcome.xml"),
    )?;
    let mut app = Workspace::start_with_core(&mut runtime, sources, root, core)?;
    app.set_desktop_context(
        &mut runtime,
        DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            ..DesktopContext::default()
        },
    )?;
    let mut click = |app: &mut Workspace, id: &str| -> Result<(), String> {
        let mut event = gesture(app, id, serde_json::Value::Null);
        event.public_id = Some(id.into());
        event.value = None;
        app.dispatch(&mut runtime, &[event])?;
        if id.starts_with("provider-") {
            let Some(DesktopRequest::ProviderAccess(request)) = app.take_desktop_request() else {
                return Err(format!("missing native request for {id}"));
            };
            app.apply_provider_access(&mut runtime, request)?;
        }
        Ok(())
    };
    let a = app.core.subject(OTHER)?;
    let b = app.apps[&FILES].subject.clone();
    let board = app.apps[&BOARD].subject.clone();
    assert_eq!(app.core.resolve_dependency(&board, Operation::Save, 1)?, a);
    assert_eq!(app.save_provider()?, b);
    assert_eq!(app.provider_allowed(Link::Save), phase == "revoke");
    println!(
        "phase={phase} pid={} receipt={:?}",
        process::id(),
        app.receipt
    );
    click(&mut app, "nav-apps")?;
    if phase == "save" {
        click(&mut app, "provider-save-allow")?;
        assert!(!app.provider_allowed(Link::Save));
        click(&mut app, "provider-save-confirm")?;
        assert!(app.provider_allowed(Link::Save));
        for id in [
            "provider-collect-allow",
            "provider-collect-confirm",
            "nav-reader",
            "collect",
            "save-as",
        ] {
            click(&mut app, id)?;
        }
        assert!(app.picker.is_some());
        click(&mut app, "save-documents")?;
        if let Some((id, _)) = &app.active_task {
            app.core
                .tasks()
                .watch(&b, id)?
                .wait(Duration::from_secs(10))?;
            app.poll(&mut runtime)?;
        }
    } else {
        if phase == "revoke" {
            click(&mut app, "provider-save-revoke")?;
        }
        assert!(!app.provider_allowed(Link::Save));
        click(&mut app, "nav-files")?;
        let receipt = app
            .scene()
            .find_by_public_id("file-receipt")
            .expect("Files receipt");
        assert!(app.scene().text_content(receipt).contains("Verified"));
    }
    let Some(Receipt::Saved { file, sha256, .. }) = &app.receipt else {
        return Err(format!("missing verified save: {:?}", app.receipt));
    };
    assert_eq!(*sha256, app.articles[0].id);
    assert_eq!(sha256_hex(&fs::read(app.root.join(file)).unwrap()), *sha256);
    assert_eq!(app.core.tasks().history(&b)?.len(), 1);
    assert!(app.core.tasks().history(&a)?.is_empty());
    assert!(!app.core.exchange().has_grant(&board, &a, Operation::Save, 1));
    if phase == "verify" {
        assert!(app.core.close(b.app()));
        assert!(app.save_provider().is_err());
        assert_eq!(app.core.resolve_dependency(&board, Operation::Save, 1)?, a);
    }
    app.close(&mut runtime);
    Ok(())
}
