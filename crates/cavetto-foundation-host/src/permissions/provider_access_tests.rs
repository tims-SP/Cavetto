//! Spec: docs/specs/runtime-and-core.md (CON-EXCHANGE-LEASE, CTR-APP-ECOSYSTEM-ARCH)
//! The native dispatcher alone calls apply_provider_access. Drive the normal
//! VM boundary to prove that JS, stale clicks and discarded requests cannot.
use super::*;
use crate::provider_access::Link::{Collect, Save};

fn desktop(app: &mut Workspace, runtime: &mut Runtime) -> Result<(), String> {
    app.set_desktop_context(
        runtime,
        DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            ..DesktopContext::default()
        },
    )
}

fn apps(app: &mut Workspace, runtime: &mut Runtime) -> Result<(), String> {
    let event = gesture(
        app,
        "nav-apps",
        json!({"action":"workspace","section":"apps"}),
    );
    app.dispatch(runtime, &[event])
}

fn request(
    app: &mut Workspace,
    runtime: &mut Runtime,
    capability: &str,
    change: &str,
) -> Result<ProviderAccessRequest, String> {
    let event = gesture(
        app,
        &format!("provider-{capability}-{change}"),
        json!({"action": "provider_access","capability":capability,"change":change}),
    );
    app.dispatch(runtime, &[event])?;
    let Some(DesktopRequest::ProviderAccess(value)) = app.take_desktop_request() else {
        return Err("expected a host-managed request".into());
    };
    assert!(app.take_desktop_request().is_none());
    assert_eq!(value.capability(), capability);
    assert_eq!(value.version(), 1);
    assert_eq!(value.allow(), change != "revoke");
    if capability == "collect" {
        assert_eq!(
            (value.caller(), value.provider()),
            (APPS[READER], APPS[BOARD])
        );
    } else {
        assert_eq!(
            (value.caller(), value.provider()),
            (APPS[BOARD], APPS[FILES])
        );
    }
    Ok(value)
}

fn act(
    app: &mut Workspace,
    runtime: &mut Runtime,
    capability: &str,
    change: &str,
) -> Result<(), String> {
    let action = request(app, runtime, capability, change)?;
    app.apply_provider_access(runtime, action)
}

#[test]
fn access_requires_two_verified_presses_and_does_not_resurrect_retired_leases() -> Result<(), String>
{
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root.clone())?;
    assert!(app.provider_allowed(Collect) && app.provider_allowed(Save));
    let article = app.articles[0].clone();
    send(&mut app, &mut runtime, SHELL, json!({"action":"reader"}))?;
    send(
        &mut app,
        &mut runtime,
        READER,
        json!({"action":"collect","id":article.id}),
    )?;
    let reader = app.apps[&READER].subject.clone();
    let board = app.apps[&BOARD].subject.clone();
    let files = app.apps[&FILES].subject.clone();
    let lease =
        app.core
            .exchange()
            .collect(&reader, &board, &app.resources[0], Duration::from_secs(30))?;
    app.core.exchange().delegate_save(&reader, &lease, &files)?;
    let outstanding = app.core.exchange().request_save(&board, &files, &lease)?;
    apps(&mut app, &mut runtime)?;
    assert!(request(&mut app, &mut runtime, "collect", "revoke").is_err());
    desktop(&mut app, &mut runtime)?;
    // A native-role control with the wrong ID and a right ID with a forged
    // additional recipient are both rejected by the host.
    for (id, data) in [
        (
            "provider-save-revoke",
            json!({"action":"provider_access","capability":"collect","change":"revoke"}),
        ),
        (
            "provider-collect-revoke",
            json!({"action":"provider_access","capability":"collect","change":"revoke","provider":"books"}),
        ),
    ] {
        let forged = gesture(&app, id, data);
        assert!(app.dispatch(&mut runtime, &[forged]).is_err());
        assert!(app.take_desktop_request().is_none());
    }
    let stale = request(&mut app, &mut runtime, "collect", "revoke")?;
    assert!(app.provider_allowed(Collect)); // An RPC would drop the request here.
    apps(&mut app, &mut runtime)?;
    assert!(app.apply_provider_access(&mut runtime, stale).is_err());
    assert!(app.provider_allowed(Collect));
    act(&mut app, &mut runtime, "collect", "revoke")?;
    assert!(!app.provider_allowed(Collect) && app.provider_allowed(Save));
    assert!(app.core.exchange().read(&board, &lease).is_err());
    let hidden = app.provider_payload(BOARD)?.unwrap();
    assert_eq!(hidden["items"][0]["title"], "Article unavailable");
    assert_eq!(hidden["saveBlocked"], true);
    send(&mut app, &mut runtime, SHELL, json!({"action":"board"}))?;
    assert_eq!(hidden["items"][0]["canRead"], false);
    assert!(send(
        &mut app,
        &mut runtime,
        BOARD,
        json!({"action": "read_collected", "id": article.id})
    )
    .is_err());
    send(
        &mut app,
        &mut runtime,
        BOARD,
        json!({"action":"save_as","id":article.id}),
    )
    .unwrap_err();
    assert!(app.picker.is_none());
    let blocked = app.workspace_state(&runtime);
    assert_eq!(blocked["blockedConnection"], "collect");
    assert!(blocked["access"].is_null());
    apps(&mut app, &mut runtime)?;
    assert!(request(&mut app, &mut runtime, "collect", "confirm").is_err());
    assert!(app.workspace_state(&runtime)["blockedConnection"].is_null());
    let _discarded = request(&mut app, &mut runtime, "collect", "allow")?;
    assert!(request(&mut app, &mut runtime, "collect", "confirm").is_err());
    act(&mut app, &mut runtime, "collect", "allow")?;
    assert!(!app.provider_allowed(Collect));
    let review = app.scene().revision();
    assert!(!app.show_find(&mut runtime)?);
    assert_eq!(app.scene().revision(), review);
    assert!(app.take_desktop_request().is_none());
    assert!(!app.provider_allowed(Collect));
    let cancel = gesture(
        &app,
        "provider-collect-cancel",
        json!({"action":"dismiss_provider_access"}),
    );
    app.dispatch(&mut runtime, &[cancel])?;
    assert!(request(&mut app, &mut runtime, "collect", "confirm").is_err());
    act(&mut app, &mut runtime, "collect", "allow")?;
    let confirm = request(&mut app, &mut runtime, "collect", "confirm")?;
    assert!(!app.provider_allowed(Collect));
    app.apply_provider_access(&mut runtime, confirm.clone())?;
    assert!(app.apply_provider_access(&mut runtime, confirm).is_err());
    assert!(app.provider_allowed(Collect) && app.provider_allowed(Save));
    assert!(app
        .core
        .exchange()
        .accept_save(&files, outstanding)
        .is_err());
    assert_eq!(
        app.provider_payload(BOARD)?.unwrap()["items"][0]["title"],
        article.title
    );
    act(&mut app, &mut runtime, "save", "revoke")?;
    app.close(&mut runtime);
    let mut reopened = Workspace::start(&mut runtime, dashboard_sources(), root)?;
    assert!(reopened.provider_allowed(Collect) && !reopened.provider_allowed(Save));
    assert_eq!(
        reopened.provider_payload(BOARD)?.unwrap()["saveBlocked"],
        true
    );
    assert!(reopened.workspace_state(&runtime)["blockedConnection"].is_null());
    desktop(&mut reopened, &mut runtime)?;
    assert_eq!(reopened.workspace_state(&runtime)["blockedConnection"], "save");
    send(
        &mut reopened,
        &mut runtime,
        SHELL,
        json!({"action": "board"}),
    )?;
    send(
        &mut reopened,
        &mut runtime,
        BOARD,
        json!({"action": "read_collected", "id": article.id}),
    )?;
    assert_eq!(reopened.active, READER);
    apps(&mut reopened, &mut runtime)?;
    act(&mut reopened, &mut runtime, "save", "allow")?;
    act(&mut reopened, &mut runtime, "save", "confirm")?;
    let home = json!({"action":"workspace","section":"home"});
    send(&mut reopened, &mut runtime, SHELL, home)?;
    assert!(reopened.workspace_state(&runtime)["blockedConnection"].is_null());
    reopened.close(&mut runtime);
    Ok(())
}

#[test]
fn granting_access_binds_both_release_and_epoch_and_retains_explicit_revocations(
) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let sources = |version, installation| {
        let mut sources = dashboard_sources();
        sources.bundles[FILES] =
            installed_provider(APPS[FILES], &[], Some(version), Some(installation));
        sources
    };
    let mut app = Workspace::start(&mut runtime, sources(1, "installation:1"), root.clone())?;
    desktop(&mut app, &mut runtime)?;
    apps(&mut app, &mut runtime)?;
    act(&mut app, &mut runtime, "collect", "revoke")?;
    assert!(app.provider_allowed(Save));
    app.reload_with(&mut runtime, sources(2, "installation:1"), |_, _| Ok(()))?;
    assert!(!app.provider_allowed(Save) && !app.provider_allowed(Collect));
    app.reload_with(&mut runtime, sources(1, "installation:1"), |_, _| Ok(()))?;
    assert!(!app.provider_allowed(Save));
    apps(&mut app, &mut runtime)?;
    act(&mut app, &mut runtime, "save", "allow")?;
    act(&mut app, &mut runtime, "save", "confirm")?;
    assert!(app.provider_allowed(Save));
    app.reload_with(&mut runtime, sources(1, "installation:2"), |_, _| Ok(()))?;
    assert!(!app.provider_allowed(Save) && !app.provider_allowed(Collect));
    let index = app
        .core
        .spaces()
        .system_root
        .join("presentation/provider-access.json");
    app.close(&mut runtime);
    fs::remove_file(&index).unwrap();
    let mut app = Workspace::start(&mut runtime, sources(1, "installation:2"), root.clone())?;
    assert!(!app.provider_allowed(Save) && !app.provider_allowed(Collect));
    desktop(&mut app, &mut runtime)?;
    apps(&mut app, &mut runtime)?;
    act(&mut app, &mut runtime, "save", "allow")?;
    let confirm = request(&mut app, &mut runtime, "save", "confirm")?;
    fs::write(&index, b"bad").unwrap();
    assert!(app.apply_provider_access(&mut runtime, confirm).is_err());
    assert!(!app.provider_allowed(Save));
    app.close(&mut runtime);
    let mut app = Workspace::start(&mut runtime, sources(1, "installation:2"), root)?;
    desktop(&mut app, &mut runtime)?;
    apps(&mut app, &mut runtime)?;
    assert_eq!(app.provider_state()["unreadable"], true);
    assert!(request(&mut app, &mut runtime, "save", "allow").is_err());
    assert_eq!(fs::read(&index).unwrap(), b"bad");
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn revoking_save_cancels_a_waiting_task_without_blocking_other_operations() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root.clone())?;
    desktop(&mut app, &mut runtime)?;
    let article = app.articles[0].id.clone();
    let lock = fs::File::create(root.join(".save.lock")).unwrap();
    lock.lock().unwrap();
    send(&mut app, &mut runtime, SHELL, json!({"action":"reader"}))?;
    send(
        &mut app,
        &mut runtime,
        READER,
        json!({"action":"collect","id":article}),
    )?;
    send(
        &mut app,
        &mut runtime,
        BOARD,
        json!({"action":"save_as","id":article}),
    )?;
    send(&mut app, &mut runtime, FILES, json!({"action":"documents"}))?;
    assert!(app.saving());
    apps(&mut app, &mut runtime)?;
    act(&mut app, &mut runtime, "save", "revoke")?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.saving() {
        assert!(Instant::now() < deadline);
        app.poll(&mut runtime)?;
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(app.provider_allowed(Collect) && !app.provider_allowed(Save));
    assert!(matches!(app.receipt, Some(Receipt::Cancelled)));
    assert!(storage::files(&root).unwrap().is_empty());
    app.close(&mut runtime);
    Ok(())
}

// Exercise real atomic replacement with a readable index and no permission
// to create a sibling temporary file. Run as an ordinary desktop user.
#[cfg(unix)]
fn fail_write(app: &mut Workspace, runtime: &mut Runtime, press: ProviderAccessRequest) {
    use std::os::unix::fs::PermissionsExt;

    let folder = app.core.spaces().system_root.join("presentation");
    let permissions = fs::metadata(&folder).unwrap().permissions();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
    let result = app.apply_provider_access(runtime, press);
    fs::set_permissions(&folder, permissions).unwrap();
    assert!(result.is_err());
    assert!(!app.provider_allowed(Collect) && !app.provider_allowed(Save));
}

#[cfg(unix)]
#[test]
fn failed_revoke_only_retries_the_same_denial_and_reopens_denied() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root.clone())?;
    desktop(&mut app, &mut runtime)?;
    apps(&mut app, &mut runtime)?;
    let index = app
        .core
        .spaces()
        .system_root
        .join("presentation/provider-access.json");
    let original = fs::read(&index).unwrap();
    let press = request(&mut app, &mut runtime, "collect", "revoke")?;
    fail_write(&mut app, &mut runtime, press.clone());
    assert_eq!(fs::read(&index).unwrap(), original);
    let state = app.provider_state();
    assert_eq!(state["retryRevoke"], "collect");
    assert_eq!(state["available"], false);
    assert_eq!(state["unreadable"], false);
    assert!(app.apply_provider_access(&mut runtime, press).is_err());
    app.set_desktop_context(&mut runtime, DesktopContext::default())?;
    assert!(app.provider_state()["retryRevoke"].is_null());
    assert!(request(&mut app, &mut runtime, "collect", "revoke").is_err());
    desktop(&mut app, &mut runtime)?;
    assert_eq!(app.provider_state()["retryRevoke"], "collect");
    for change in ["allow", "confirm"] {
        for link in ["collect", "save"] {
            assert!(request(&mut app, &mut runtime, link, change).is_err());
        }
    }
    assert!(request(&mut app, &mut runtime, "save", "revoke").is_err());
    assert_eq!(fs::read(&index).unwrap(), original);
    let again = request(&mut app, &mut runtime, "collect", "revoke")?;
    fail_write(&mut app, &mut runtime, again);
    assert_eq!(app.provider_state()["retryRevoke"], "collect");
    let stale = request(&mut app, &mut runtime, "collect", "revoke")?;
    apps(&mut app, &mut runtime)?;
    assert!(app.apply_provider_access(&mut runtime, stale).is_err());
    assert_eq!(fs::read(&index).unwrap(), original);
    let retry = request(&mut app, &mut runtime, "collect", "revoke")?;
    app.apply_provider_access(&mut runtime, retry.clone())?;
    assert!(app.apply_provider_access(&mut runtime, retry).is_err());
    assert!(app.provider_state()["retryRevoke"].is_null());
    assert!(!app.provider_allowed(Collect) && !app.provider_allowed(Save));
    let mut expected: Value = serde_json::from_slice(&original).unwrap();
    expected["collect"] = json!("Revoked");
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&index).unwrap()).unwrap(),
        expected
    );
    app.close(&mut runtime);
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root)?;
    assert!(!app.provider_allowed(Collect) && app.provider_allowed(Save));
    desktop(&mut app, &mut runtime)?;
    apps(&mut app, &mut runtime)?;
    assert!(request(&mut app, &mut runtime, "collect", "confirm").is_err());
    act(&mut app, &mut runtime, "collect", "allow")?;
    assert!(!app.provider_allowed(Collect));
    act(&mut app, &mut runtime, "collect", "confirm")?;
    assert!(app.provider_allowed(Collect));
    app.close(&mut runtime);
    Ok(())
}

#[cfg(unix)]
#[test]
fn retry_preserves_replaced_policy_and_handles_a_completed_rename() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    for case in ["corrupt", "changed", "renamed"] {
        let mut app = Workspace::start(&mut runtime, dashboard_sources(), dir.path().join(case))?;
        desktop(&mut app, &mut runtime)?;
        apps(&mut app, &mut runtime)?;
        let index = app
            .core
            .spaces()
            .system_root
            .join("presentation/provider-access.json");
        let press = request(&mut app, &mut runtime, "save", "revoke")?;
        fail_write(&mut app, &mut runtime, press);
        assert_eq!(app.provider_state()["retryRevoke"], "save");
        let mut policy: Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
        policy["save"] = json!("Revoked");
        if case == "changed" {
            policy["collect"]["Allowed"][0]["installation"] = json!("different");
        }
        let bytes = if case == "corrupt" {
            b"bad".to_vec()
        } else {
            serde_json::to_vec(&policy).unwrap()
        };
        fs::write(&index, &bytes).unwrap();
        let result = act(&mut app, &mut runtime, "save", "revoke");
        assert!(!app.provider_allowed(Collect) && !app.provider_allowed(Save));
        assert!(app.provider_state()["retryRevoke"].is_null());
        if case == "renamed" {
            result?;
            assert_eq!(
                serde_json::from_slice::<Value>(&fs::read(&index).unwrap()).unwrap(),
                policy
            );
            act(&mut app, &mut runtime, "save", "allow")?;
            let confirm = request(&mut app, &mut runtime, "save", "confirm")?;
            fail_write(&mut app, &mut runtime, confirm);
            assert!(app.provider_state()["retryRevoke"].is_null());
            assert_eq!(
                serde_json::from_slice::<Value>(&fs::read(&index).unwrap()).unwrap(),
                policy
            );
        } else {
            assert!(result.is_err());
            assert_eq!(fs::read(&index).unwrap(), bytes);
        }
        assert_eq!(app.provider_state()["unreadable"], true);
        assert!(request(&mut app, &mut runtime, "save", "allow").is_err());
        app.close(&mut runtime);
    }
    Ok(())
}
