//! Spec: docs/specs/runtime-and-core.md (CON-EXCHANGE-LEASE)
use super::*;
use crate::{bundled_manifest, sha256_hex, Feature, Manifest, Receipt};

const OTHER: &str = "fixture-a";

fn start(runtime: &mut Runtime, root: PathBuf, prefer_other: bool) -> Result<Workspace, String> {
    let mut core = Core::open(&root)?;
    let mut board = bundled_manifest(APPS[BOARD])?;
    let dep = &mut board.dependencies[0];
    dep.alternatives.push(OTHER.into());
    if prefer_other {
        std::mem::swap(&mut dep.provider, &mut dep.alternatives[0]);
    }
    let mut other = Manifest::new(OTHER, "cavetto", 1, 1);
    other.provides.push(Feature::new(Operation::Save, 1));
    other.capabilities.push("file.picker".into());
    for manifest in [board, other] {
        if core
            .install_status(&manifest.app)
            .map_err(|e| e.to_string())?
            .is_some()
        {
            continue;
        }
        let package = manifest.pack(b"fixture")?;
        core.import_package(&package, &sha256_hex(&package))?;
    }
    core.activate(OTHER, |_| Ok(()))?;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sources = Sources::load(
        &repo.join("dist"),
        "release",
        &repo.join("apps/foundation/welcome.xml"),
    )?;
    let mut app = Workspace::start_with_core(runtime, sources, root, core)?;
    app.set_desktop_context(
        runtime,
        DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            ..DesktopContext::default()
        },
    )?;
    Ok(app)
}

#[test]
#[ignore = "requires node tools/build.mjs --foundation --profile=release"]
fn retiring_the_selected_receiver_never_routes_to_the_alternative() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = start(&mut runtime, dir.path().join("library"), false)?;
    let a = app.core.subject(OTHER)?;
    let b = app.apps[&FILES].subject.clone();
    let board = app.apps[&BOARD].subject.clone();
    let candidates = app.core.exchange().providers(Operation::Save, 1);
    assert!(candidates.len() == 2 && candidates.contains(&a) && candidates.contains(&b));
    click(&mut app, &mut runtime, "nav-apps")?;
    assert!(app.provider_request(Link::Save, Change::Allow).is_err());
    assert!(app
        .provider_request(Link::Save, Change::Select([0; 32]))
        .is_err());
    click(&mut app, &mut runtime, "provider-save-allow")?;
    assert!(!app.provider_allowed(Link::Save));
    let mut confirm = gesture(&app, "provider-save-confirm", Value::Null);
    confirm.public_id = Some("provider-save-confirm".into());
    confirm.value = None;
    app.dispatch(&mut runtime, &[confirm])?;
    let Some(DesktopRequest::ProviderAccess(stale)) = app.take_desktop_request() else {
        return Err("missing confirmation".into());
    };
    // Withdrawal may race the native verification before the next paint.
    app.core.exchange().retire(&b);
    assert!(app
        .apply_provider_access(&mut runtime, stale.clone())
        .is_err());
    app.core.exchange().register(&b, Operation::Save, 1)?;
    assert!(app.apply_provider_access(&mut runtime, stale).is_err());
    app.publish(&mut runtime)?;
    assert!(!app.provider_allowed(Link::Save));
    for id in [
        "provider-save-allow",
        "provider-save-confirm",
        "provider-collect-allow",
        "provider-collect-confirm",
    ] {
        click(&mut app, &mut runtime, id)?;
    }
    assert_eq!(app.save_provider()?, b);
    assert!(app
        .core
        .exchange()
        .has_grant(&board, &b, Operation::Save, 1));
    assert!(!app
        .core
        .exchange()
        .has_grant(&board, &a, Operation::Save, 1));
    for id in ["nav-reader", "collect", "save-as", "save-documents"] {
        click(&mut app, &mut runtime, id)?;
    }
    if let Some((id, _)) = &app.active_task {
        app.core
            .tasks()
            .watch(&b, id)?
            .wait(Duration::from_secs(10))?;
        app.poll(&mut runtime)?;
    }
    let Some(Receipt::Saved { file, sha256, .. }) = &app.receipt else {
        return Err("missing verified save".into());
    };
    assert_eq!(*sha256, app.articles[0].id);
    assert_eq!(
        sha256_hex(&std::fs::read(app.root.join(file)).unwrap()),
        *sha256
    );
    assert_eq!(app.core.tasks().history(&b)?.len(), 1);
    assert!(app.core.tasks().history(&a)?.is_empty());
    assert!(app.core.close(b.app()));
    assert_eq!(app.core.resolve_dependency(&board, Operation::Save, 1)?, a);
    assert!(app.mounted_save_recipient(&board).is_err());
    assert!(!app.provider_allowed(Link::Save));
    assert!(
        app.save_provider().is_err(),
        "save route silently changed to A"
    );
    app.close(&mut runtime);
    Ok(())
}

#[test]
#[ignore = "requires node tools/build.mjs --foundation --profile=release"]
fn newly_negotiated_recipient_needs_a_current_explicit_choice() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let mut prior = None;
    for launch in 0..3 {
        let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
        let mut app = start(&mut runtime, root.clone(), true)?;
        let a = app.core.subject(OTHER)?;
        let b = app.apps[&FILES].subject.clone();
        let board = app.apps[&BOARD].subject.clone();
        assert_eq!(app.core.resolve_dependency(&board, Operation::Save, 1)?, a);
        click(&mut app, &mut runtime, "nav-apps")?;
        assert_eq!(app.provider_allowed(Link::Save), launch == 1);
        if launch == 1 {
            // The same installations retain only B's explicitly confirmed grant.
            assert_eq!(app.mounted_save_recipient(&board)?, b);
            click(&mut app, &mut runtime, "provider-save-revoke")?;
        }
        assert!(!app.provider_allowed(Link::Save));
        assert!(app.scene().find_by_public_id("provider-save-allow").is_some());
        assert!(app.provider_request(Link::Save, Change::Allow).is_err());
        if let Some(choice) = prior {
            assert!(app
                .provider_request(Link::Save, Change::Select(choice))
                .is_err());
        }
        let offer = app.connection(Link::Save)?;
        assert_eq!(offer.provider, b);
        prior = Some(offer.choice());
        if launch == 0 {
            click(&mut app, &mut runtime, "provider-save-allow")?;
            assert!(!app.provider_allowed(Link::Save));
            click(&mut app, &mut runtime, "provider-save-confirm")?;
            assert!(app.provider_allowed(Link::Save));
            assert_eq!(app.mounted_save_recipient(&board)?, b);
        }
        assert!(!app.core.exchange().has_grant(&board, &a, Operation::Save, 1));
        assert_eq!(app.core.resolve_dependency(&board, Operation::Save, 1)?, a);
        if launch == 2 {
            assert!(app.core.close(b.app()));
            assert!(app.mounted_save_recipient(&board).is_err());
            assert!(app.connection(Link::Save).is_err());
        }
        app.close(&mut runtime);
    }
    Ok(())
}
