//! Spec: docs/specs/runtime-and-core.md (CON-EXCHANGE-LEASE, CTR-APP-ECOSYSTEM-ARCH)
use super::*;
use crate::{permissions::gesture, DesktopContext, DesktopRequest, Sources, HOME};
use std::{path::Path, time::Duration};

fn click(app: &mut Workspace, runtime: &mut Runtime, id: &str) -> Result<(), String> {
    let mut event = gesture(app, id, Value::Null);
    event.public_id = Some(id.into());
    event.value = None;
    app.dispatch(runtime, &[event])?;
    if id.starts_with("provider-") {
        let Some(DesktopRequest::ProviderAccess(request)) = app.take_desktop_request() else {
            return Err(format!("missing native request for {id}"));
        };
        app.apply_provider_access(runtime, request)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires node tools/build.mjs --foundation --profile=release"]
fn save_review_expires_when_the_declared_recipient_disappears() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sources = Sources::load(
        &root.join("dist"),
        "release",
        &root.join("apps/foundation/welcome.xml"),
    )?;
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, sources, dir.path().join("library"))?;
    app.set_desktop_context(
        &mut runtime,
        DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            ..DesktopContext::default()
        },
    )?;
    let files = app.apps[&FILES].subject.clone();
    let board = app.apps[&BOARD].subject.clone();
    let reader = app.apps[&READER].subject.clone();
    let other = app.apps[&HOME].subject.clone();
    let present = |app: &Workspace, id: &str| app.scene().find_by_public_id(id).is_some();
    assert_eq!(
        app.core.exchange().providers(Operation::Save, 1).as_slice(),
        std::slice::from_ref(&files)
    );
    // A registry entry alone is neither a declared recipient nor a grant.
    app.core.exchange().register(&other, Operation::Save, 1)?;
    for id in ["nav-apps", "provider-save-revoke", "provider-save-allow"] {
        click(&mut app, &mut runtime, id)?;
    }
    assert_eq!(app.save_provider()?, files);
    assert!(present(&app, "provider-save-confirm"));
    let label = app
        .scene()
        .find_by_public_id("provider-save-recipient")
        .unwrap();
    let text = app.scene().text_content(label);
    assert_eq!(text, format!("Save v1 · {}", files.app()));
    assert!(!app.provider_allowed(Link::Save));
    app.core.exchange().retire(&files);
    app.publish(&mut runtime)?;
    assert!(app.save_provider().is_err());
    assert!(!app
        .core
        .exchange()
        .has_grant(&board, &other, Operation::Save, 1));
    assert!(!present(&app, "provider-save-confirm"));
    assert!(present(&app, "provider-collect-revoke"));
    assert!(present(&app, "provider-save-unavailable"));
    assert!(
        app.show_find(&mut runtime)?,
        "invisible review still blocks Find"
    );
    click(&mut app, &mut runtime, "find-close")?;
    app.core.exchange().register(&files, Operation::Save, 1)?;
    app.publish(&mut runtime)?;
    assert!(app.provider_request(Link::Save, Change::Confirm).is_err());
    for id in ["provider-save-allow", "provider-save-confirm"] {
        click(&mut app, &mut runtime, id)?;
    }
    assert!(app.provider_allowed(Link::Save));
    assert!(!app
        .core
        .exchange()
        .has_grant(&board, &other, Operation::Save, 1));

    // Exercise the actual Reader delegation and consume the request only at Files.
    let exchange = app.core.exchange();
    let lease = exchange.collect(&reader, &board, &app.resources[0], Duration::from_secs(30))?;
    exchange.delegate_save(&reader, &lease, &files)?;
    let request = || exchange.request_save(&board, &files, &lease);
    assert!(exchange.accept_save(&other, request()?).is_err());
    assert_eq!(
        exchange.accept_save(&files, request()?)?,
        exchange.read(&board, &lease)?
    );
    let outstanding = request()?;
    click(&mut app, &mut runtime, "provider-save-revoke")?;
    let exchange = app.core.exchange();
    assert!(exchange.accept_save(&files, outstanding).is_err());
    assert!(exchange.request_save(&board, &other, &lease).is_err());

    // Core can replace a generation within one instance. A review of
    // the mounted generation cannot authorize its replacement.
    click(&mut app, &mut runtime, "provider-save-allow")?;
    let next = app.core.reload(&files, |_| Ok(()))?;
    assert_eq!(next.instance(), files.instance());
    assert_ne!(next.generation(), files.generation());
    assert!(app.provider_request(Link::Save, Change::Confirm).is_err());
    // Direct Core reload retires the mount. Check the access projection
    // before any replacement VM has been mounted.
    let state = app.provider_state();
    assert!(!state["links"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["capability"] == "save"));
    assert!(!app.access.reviewing());
    assert!(!app
        .core
        .exchange()
        .has_grant(&board, &next, Operation::Save, 1));
    app.close(&mut runtime);
    Ok(())
}


#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires same-version Foundation release JavaScript and a non-root process"]
fn retry_persists_only_the_revoked_connection_across_processes() -> Result<(), String> {
    use crate::StorageSpaces;
    use std::{fs, os::unix::fs::PermissionsExt, process};

    const PROFILE: &str = "CAVETTO_TEST_REVOKE_RETRY_PROFILE";
    const PHASE: &str = "CAVETTO_TEST_REVOKE_RETRY_PHASE";
    const TEST: &str =
        "provider_access::tests::retry_persists_only_the_revoked_connection_across_processes";

    let Some(profile) = std::env::var_os(PROFILE) else {
        let isolated = tempfile::tempdir().map_err(|error| error.to_string())?;
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        let mut pids = Vec::new();
        for phase in ["retry", "reopen"] {
            let mut child = process::Command::new(&exe)
                .args(["--exact", TEST, "--ignored", "--nocapture"])
                .env(PROFILE, isolated.path())
                .env(PHASE, phase)
                .spawn()
                .map_err(|error| error.to_string())?;
            pids.push(child.id());
            let status = child.wait().map_err(|error| error.to_string())?;
            assert!(status.success(), "{phase} process exited with {status}");
        }
        assert_ne!(pids[0], pids[1]);
        println!("revoke-retry processes: committed in {}, reopened in {}", pids[0], pids[1]);
        return Ok(());
    };

    let phase = std::env::var(PHASE).map_err(|error| error.to_string())?;
    let profile = Path::new(&profile);
    let spaces = StorageSpaces::unified(profile);
    let policy = spaces.system_root.join("presentation/provider-access.json");
    let read_policy = || fs::read(&policy).map_err(|error| error.to_string());
    let before_open = (phase == "reopen").then(|| read_policy()).transpose()?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sources = Sources::load(&root.join("dist"), "release", &root.join("apps/foundation/welcome.xml"))?;
    let mut runtime = Runtime::new(profile.join("vm"), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, sources, spaces)?;
    app.set_desktop_context(
        &mut runtime,
        DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            ..DesktopContext::default()
        },
    )?;
    click(&mut app, &mut runtime, "nav-apps")?;
    let files = app.apps[&FILES].subject.clone();
    assert_eq!(
        app.core.exchange().providers(Operation::Save, 1).as_slice(),
        std::slice::from_ref(&files)
    );
    let retry_banner = |app: &Workspace| app.scene().find_by_public_id("provider-revoke-failed");
    match phase.as_str() {
        "retry" => {
            assert!(app.provider_allowed(Link::Collect) && app.provider_allowed(Link::Save));
            let before = read_policy()?;
            let dir = policy.parent().expect("policy has a parent directory");
            let permissions = fs::metadata(dir).map_err(|error| error.to_string())?.permissions();
            fs::set_permissions(dir, fs::Permissions::from_mode(0o500)).map_err(|error| error.to_string())?;
            let failed = click(&mut app, &mut runtime, "provider-collect-revoke");
            fs::set_permissions(dir, permissions).map_err(|error| error.to_string())?;
            assert!(failed.is_err());
            assert_eq!(read_policy()?, before);
            assert!(!app.provider_allowed(Link::Collect) && !app.provider_allowed(Link::Save));
            assert!(retry_banner(&app).is_some());
            let retry_button = app.scene().find_by_public_id("provider-collect-revoke")
                .expect("the original target exposes Retry on the Apps page");
            assert_eq!(app.scene().text_content(retry_button), "Retry revocation");

            click(&mut app, &mut runtime, "provider-collect-revoke")?;
            assert!(retry_banner(&app).is_none());
            assert!(app.status.starts_with("Revocation saved."));
            assert!(!app.provider_allowed(Link::Collect) && !app.provider_allowed(Link::Save));
            let mut expected: Value = serde_json::from_slice(&before).map_err(|error| error.to_string())?;
            expected["collect"] = json!("Revoked");
            assert_eq!(serde_json::from_slice::<Value>(&read_policy()?).map_err(|error| error.to_string())?, expected);
            println!("retry: Apps showed Retry revocation and saved only the Collect denial");
        }
        "reopen" => {
            assert_eq!(read_policy()?, before_open.expect("reopen has a persisted policy"));
            assert!(!app.provider_allowed(Link::Collect) && app.provider_allowed(Link::Save));
            assert!(retry_banner(&app).is_none());
            assert!(app.scene().find_by_public_id("provider-collect-allow").is_some());
            assert!(app.scene().find_by_public_id("provider-save-revoke").is_some());
            println!("reopen: Collect denied, Save allowed, policy unchanged");
        }
        _ => return Err("unknown revoke-retry subprocess phase".into()),
    }
    app.close(&mut runtime);
    Ok(())
}

mod negotiated;
