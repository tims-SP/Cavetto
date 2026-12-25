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

/// Exercises the workspace projection and policy without iOS device input.
#[test]
fn ios_article_review_requires_explicit_regrant_after_reopen() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
    let root = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root.clone())?;
    let ios = || DesktopContext {
        platform: "ios".into(),
        ios_connections_available: true,
        ..DesktopContext::default()
    };
    apps(&mut app, &mut runtime)?;
    app.set_desktop_context(
        &mut runtime,
        DesktopContext {
            platform: "ios".into(),
            ..DesktopContext::default()
        },
    )?;
    assert_eq!(app.provider_state()["available"], false);
    assert!(request(&mut app, &mut runtime, "collect", "revoke").is_err());
    app.set_desktop_context(&mut runtime, ios())?;
    assert!(!app.dashboard.provider_management() && !app.dashboard.has_native_picker());
    assert_eq!(app.provider_state()["available"], true);
    assert_eq!(app.provider_state()["links"].as_array().map(Vec::len), Some(2));
    assert!(app
        .provider_request(
            crate::provider_access::Link::BooksCollect,
            crate::provider_access::Change::Allow
        )
        .is_err());
    for capability in ["collect", "save"] {
        act(&mut app, &mut runtime, capability, "revoke")?;
    }
    app.close(&mut runtime);

    let mut reopened = Workspace::start(&mut runtime, dashboard_sources(), root)?;
    let policy = reopened
        .core
        .spaces()
        .system_root
        .join("presentation/provider-access.json");
    let revoked = fs::read(&policy).map_err(|error| error.to_string())?;
    // The iOS flag is inert when projected to another platform.
    reopened.set_desktop_context(
        &mut runtime,
        DesktopContext {
            platform: "linux".into(),
            ..ios()
        },
    )?;
    assert_eq!(reopened.provider_state()["available"], false);
    reopened.set_desktop_context(&mut runtime, ios())?;
    assert!(!reopened.provider_allowed(Collect) && !reopened.provider_allowed(Save));
    assert_eq!(fs::read(&policy).map_err(|error| error.to_string())?, revoked);
    apps(&mut reopened, &mut runtime)?;
    assert!(request(&mut reopened, &mut runtime, "collect", "confirm").is_err());
    act(&mut reopened, &mut runtime, "collect", "allow")?;
    assert!(!reopened.provider_allowed(Collect) && !reopened.provider_allowed(Save));
    act(&mut reopened, &mut runtime, "collect", "confirm")?;
    assert!(reopened.provider_allowed(Collect) && !reopened.provider_allowed(Save));

    assert!(request(&mut reopened, &mut runtime, "save", "confirm").is_err());
    let access = reopened.provider_state();
    let choice = access["links"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["capability"] == "save"))
        .ok_or("missing Files connection")?["choice"]
        .clone();
    let select = gesture(
        &reopened,
        "provider-save-allow",
        json!({"action":"provider_access","capability":"save","change":{"select":choice}}),
    );
    reopened.dispatch(&mut runtime, &[select])?;
    let Some(DesktopRequest::ProviderAccess(review)) = reopened.take_desktop_request() else {
        return Err("missing save review".into());
    };
    reopened.apply_provider_access(&mut runtime, review)?;
    assert!(!reopened.provider_allowed(Save));
    act(&mut reopened, &mut runtime, "save", "confirm")?;
    assert!(reopened.provider_allowed(Collect) && reopened.provider_allowed(Save));
    reopened.close(&mut runtime);
    Ok(())
}

/// Synthetic installation continuity only. No APK, signature or device input is simulated.
#[test]
fn android_retained_profile_recovers_article_connections() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = dir.path().join("apps/foundation");
    let spaces = Workspace::native_spaces(root.clone(), dir.path().join("system"))?;
    let sources = dashboard_sources();
    let article = sources.articles[0].id.clone();
    let expected = sources.articles[0].bytes.clone();
    let existing = sources.articles[1].id.clone();
    let roles = [READER, BOARD, FILES];
    // Install the actual packaged roles before the first policy-aware startup.
    // Do not create a new profile and delete its policy to imitate an old one.
    let (identities, board_dir, original) = {
        let mut core = Core::open_spaces(spaces.clone())?;
        for index in roles {
            install_bundled(&mut core, APPS[index])?;
        }
        let reader = activate_core_app(&mut core, APPS[READER])?;
        let board = activate_core_app(&mut core, APPS[BOARD])?;
        let files = activate_core_app(&mut core, APPS[FILES])?;
        let identities =
            [reader, board.clone(), files].map(|subject| subject.installation().to_owned());
        let data = core.data_dir(&board)?;
        let original = serde_json::to_vec(&[&existing]).map_err(|e| e.to_string())?;
        fs::write(data.join("board.json"), &original).map_err(|e| e.to_string())?;
        assert!(!core
            .spaces()
            .system_root
            .join("presentation/provider-access.json")
            .exists());
        (identities, data, original)
    };
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, sources, spaces.clone())?;
    let android = || DesktopContext {
        platform: "android".into(),
        android_connections_available: true,
        ..Default::default()
    };
    assert!(!app.provider_allowed(Collect) && !app.provider_allowed(Save));
    assert_eq!(app.board.as_slice(), std::slice::from_ref(&existing));
    let hidden = app
        .provider_payload(BOARD)?
        .ok_or("missing retained Board")?;
    assert_eq!(hidden["items"][0]["canRead"], false);
    assert_eq!(hidden["saveBlocked"], true);
    apps(&mut app, &mut runtime)?;
    assert!(request(&mut app, &mut runtime, "collect", "allow").is_err());
    app.set_desktop_context(
        &mut runtime,
        DesktopContext {
            platform: "ios".into(),
            ..android()
        },
    )?;
    assert_eq!(app.provider_state()["available"], false);
    app.set_desktop_context(&mut runtime, android())?;
    assert!(!app.dashboard.provider_management() && !app.dashboard.has_native_picker());
    let state = app.provider_state();
    assert_eq!(state["available"], true);
    assert_eq!(state["links"].as_array().map(Vec::len), Some(2));
    assert!(app
        .provider_request(
            crate::provider_access::Link::BooksCollect,
            crate::provider_access::Change::Allow
        )
        .is_err());
    assert!(request(&mut app, &mut runtime, "collect", "confirm").is_err());
    // A discarded request (e.g. a non-native dispatch) cannot start a review.
    let _discarded = request(&mut app, &mut runtime, "collect", "allow")?;
    assert!(request(&mut app, &mut runtime, "collect", "confirm").is_err());
    act(&mut app, &mut runtime, "collect", "allow")?;
    assert!(!app.provider_allowed(Collect));
    act(&mut app, &mut runtime, "collect", "confirm")?;
    assert!(app.provider_allowed(Collect) && !app.provider_allowed(Save));
    send(&mut app, &mut runtime, SHELL, json!({"action":"board"}))?;
    assert_eq!(app.workspace_state(&runtime)["blockedConnection"], "save");
    assert!(send(
        &mut app,
        &mut runtime,
        BOARD,
        json!({"action":"save_as","id":existing})
    )
    .is_err());
    assert!(app.picker.is_none() && !app.saving());
    apps(&mut app, &mut runtime)?;
    assert!(request(&mut app, &mut runtime, "save", "confirm").is_err());
    // The current Shell selects the mounted recipient using the projected choice.
    let access = app.provider_state();
    let choice = access["links"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["capability"] == "save"))
        .ok_or("missing Files connection")?["choice"]
        .clone();
    let select = gesture(
        &app,
        "provider-save-allow",
        json!({
            "action":"provider_access","capability":"save","change":{"select":choice}
        }),
    );
    app.dispatch(&mut runtime, &[select])?;
    let Some(DesktopRequest::ProviderAccess(review)) = app.take_desktop_request() else {
        return Err("missing save review".into());
    };
    app.apply_provider_access(&mut runtime, review)?;
    assert!(!app.provider_allowed(Save));
    act(&mut app, &mut runtime, "save", "confirm")?;
    assert!(app.provider_allowed(Collect) && app.provider_allowed(Save));
    assert!(!app.provider_allowed(crate::provider_access::Link::BooksCollect));
    assert_eq!(
        fs::read(board_dir.join("board.json")).map_err(|e| e.to_string())?,
        original
    );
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
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.saving() {
        assert!(Instant::now() < deadline);
        app.poll(&mut runtime)?;
        std::thread::sleep(Duration::from_millis(10));
    }
    let Some(Receipt::Saved { file, sha256, .. }) = app.receipt.as_ref() else {
        return Err("missing verified save".into());
    };
    assert_eq!(sha256, &article);
    let saved = root.join(file);
    app.close(&mut runtime);
    drop(runtime);
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut reopened = Workspace::start_with_spaces(&mut runtime, dashboard_sources(), spaces)?;
    assert!(reopened.provider_allowed(Collect) && reopened.provider_allowed(Save));
    assert!(!reopened.provider_allowed(crate::provider_access::Link::BooksCollect));
    for (index, identity) in roles.into_iter().zip(identities) {
        assert_eq!(reopened.apps[&index].subject.installation(), identity);
    }
    assert_eq!(
        reopened.core.data_dir(&reopened.apps[&BOARD].subject)?,
        board_dir
    );
    assert_eq!(reopened.board.as_slice(), &[article, existing]);
    assert_eq!(fs::read(saved).map_err(|e| e.to_string())?, expected);
    reopened.close(&mut runtime);
    Ok(())
}

#[test]
fn books_excerpt_save_keeps_the_reviewed_mounted_files_recipient() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let home = spaces.home_root.clone();
    let mut core = Core::open_spaces(spaces.clone())?;
    let mut other = bundled_manifest(APPS[FILES])?;
    other.app = "fixture-a".into();
    let mut board_manifest = bundled_manifest(APPS[BOARD])?;
    let dependency = &mut board_manifest.dependencies[0];
    dependency.alternatives.push(dependency.provider.clone());
    dependency.provider = other.app.clone();
    for manifest in [&board_manifest, &other] {
        let package = manifest.pack(b"fixture")?;
        core.import_package(&package, &sha256_hex(&package))?;
    }
    // An unmounted registration is deliberately the default Core recipient.
    let fallback = core.activate(&other.app, |_| Ok(()))?;
    fs::write(home.join("source.txt"), b"Excerpt routing proof.").unwrap();
    let mut runtime = Runtime::new_with_spaces(spaces, Duration::from_secs(10))?;
    let mut app = Workspace::start_with_core(&mut runtime, dashboard_sources(), home.clone(), core)?;
    desktop(&mut app, &mut runtime)?;
    apps(&mut app, &mut runtime)?;
    let board = app.apps[&BOARD].subject.clone();
    let files = app.apps[&FILES].subject.clone();
    let books = app.apps[&BOOKS].subject.clone();
    assert_eq!(app.core.resolve_dependency(&board, Operation::Save, 1)?, fallback);
    assert!(!app.provider_allowed(Save));
    // Isolate Save selection from the independent Books-to-Board grant.
    app.core.exchange().grant(&books, &board, Operation::Collect, 1)?;
    send(&mut app, &mut runtime, SHELL, json!({"action":"books"}))?;
    send(&mut app, &mut runtime, BOOKS, json!({"action":"books_import","path":"source.txt"}))?;
    let business = app.core.data_dir(&books)?;
    let current = app.media.books.payload(&home, &business);
    send(&mut app, &mut runtime, BOOKS, json!({
        "action":"books_excerpt","revision":current["current"]["revision"],"position":0,"index":0
    }))?;
    let data = app.media.books.payload(&home, &business);
    let excerpt = &data["excerpts"][0];
    let key = excerpt["key"].as_str().ok_or("missing excerpt key")?;
    send(&mut app, &mut runtime, BOOKS, json!({"action":"books_collect","index":0,"key":key}))?;
    let save = json!({"action":"save_as","id":format!("excerpt:{key}")});
    // Even an allowed Core default cannot stand in for a mounted selection.
    app.core.exchange().grant(&board, &fallback, Operation::Save, 1)?;
    assert!(send(&mut app, &mut runtime, BOARD, save.clone()).is_err());
    assert!(app.picker.is_none() && !app.saving());

    apps(&mut app, &mut runtime)?;
    let access = app.provider_state();
    let rows = access["links"].as_array().unwrap();
    let row = rows.iter().find(|row| row["capability"] == "save").unwrap();
    assert_eq!(row["provider"], files.app());
    assert!(!rows.iter().any(|row| row["provider"] == fallback.app()));
    let select = gesture(
        &app,
        "provider-save-allow",
        json!({"action":"provider_access","capability":"save","change":{"select":row["choice"]}}),
    );
    app.dispatch(&mut runtime, &[select])?;
    let Some(DesktopRequest::ProviderAccess(review)) = app.take_desktop_request() else {
        return Err("missing native Files review".into());
    };
    assert_eq!(review.provider(), files.app());
    app.apply_provider_access(&mut runtime, review)?;
    act(&mut app, &mut runtime, "save", "confirm")?;
    assert!(app.provider_allowed(Save));

    send(&mut app, &mut runtime, SHELL, json!({"action":"board"}))?;
    send(&mut app, &mut runtime, BOARD, save.clone())
        .map_err(|error| format!("Save as must use the reviewed Files connection: {error}"))?;
    assert_eq!(app.active, FILES);
    assert!(app.picker.is_some());
    send(&mut app, &mut runtime, FILES, json!({"action":"documents"}))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.saving() && Instant::now() < deadline {
        app.poll(&mut runtime)?;
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!app.saving());
    let Some(Receipt::Saved { file, sha256, bytes }) = &app.receipt else {
        return Err("missing reviewed Files receipt".into());
    };
    let written = fs::read(home.join(file)).unwrap();
    assert!(written.starts_with(excerpt["text"].as_str().unwrap().as_bytes()));
    assert_eq!(*bytes, written.len());
    assert_eq!(*sha256, sha256_hex(&written));
    let history = app.core.tasks().history(&files)?;
    assert_eq!(history.len(), 1);
    let files_journal = app.core.data_dir(&files)?.join("last-save.json");
    let journal = fs::read(&files_journal).unwrap();
    let fallback_journal = app.core.data_dir(&fallback)?.join("last-save.json");
    let destination = home.join(file);
    assert!(!fallback_journal.try_exists().unwrap());

    apps(&mut app, &mut runtime)?;
    act(&mut app, &mut runtime, "save", "revoke")?;
    assert!(!app.provider_allowed(Save));
    send(&mut app, &mut runtime, SHELL, json!({"action":"board"}))?;
    assert!(send(&mut app, &mut runtime, BOARD, save).is_err());
    assert!(app.picker.is_none() && !app.saving());
    assert_eq!(app.core.tasks().history(&files)?, history);
    assert!(app.core.tasks().history(&fallback)?.is_empty());
    assert!(!fallback_journal.try_exists().unwrap());
    assert_eq!(fs::read(files_journal).unwrap(), journal);
    assert_eq!(fs::read(destination).unwrap(), written);
    app.close(&mut runtime);
    Ok(())
}

fn confirmed_save_origin(app: &mut Workspace) -> Option<[u8; 32]> {
    let caller = app.apps[&BOARD].subject.clone();
    let provider = app.apps[&FILES].subject.clone();
    app.read_confirmed_save_approval(&caller, &provider)
}

#[test]
fn d02_approval_origin_rejects_default_and_migrated_grants_and_changes_on_regrant(
) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root.clone())?;
    let index = app
        .core
        .spaces()
        .system_root
        .join("presentation/provider-access.json");
    assert!(app.provider_allowed(Save));
    assert!(app.save_recovery_approval().is_some());
    assert!(confirmed_save_origin(&mut app).is_none());
    let mut old: Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
    old["version"] = json!(2);
    old.as_object_mut().unwrap().remove("save_approval");
    app.close(&mut runtime);
    fs::write(&index, serde_json::to_vec(&old).unwrap()).unwrap();

    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root.clone())?;
    assert!(app.provider_allowed(Save));
    assert!(app.save_recovery_approval().is_some());
    assert!(confirmed_save_origin(&mut app).is_none());
    desktop(&mut app, &mut runtime)?;
    apps(&mut app, &mut runtime)?;
    act(&mut app, &mut runtime, "save", "revoke")?;
    assert!(confirmed_save_origin(&mut app).is_none());
    act(&mut app, &mut runtime, "save", "allow")?;
    assert!(confirmed_save_origin(&mut app).is_none());
    act(&mut app, &mut runtime, "save", "confirm")?;
    let first = confirmed_save_origin(&mut app).ok_or("explicit approval has no origin")?;
    let caller = app.apps[&BOARD].subject.clone();
    let provider = app.apps[&FILES].subject.clone();
    assert!(app
        .read_confirmed_save_approval(&provider, &caller)
        .is_none());
    app.close(&mut runtime);

    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root)?;
    assert_eq!(confirmed_save_origin(&mut app), Some(first));
    assert!(app
        .read_confirmed_save_approval(&caller, &provider)
        .is_none());
    desktop(&mut app, &mut runtime)?;
    apps(&mut app, &mut runtime)?;
    act(&mut app, &mut runtime, "save", "revoke")?;
    assert!(confirmed_save_origin(&mut app).is_none());
    act(&mut app, &mut runtime, "save", "allow")?;
    act(&mut app, &mut runtime, "save", "confirm")?;
    let regranted = confirmed_save_origin(&mut app).ok_or("regrant has no origin")?;
    assert_ne!(regranted, first);
    // An old origin record cannot restore the old consent against this policy.
    let origin = index.with_file_name("provider-approval-origin-v1.bin");
    fs::write(origin, first).unwrap();
    assert!(confirmed_save_origin(&mut app).is_none());
    assert!(app.provider_allowed(Save));
    app.close(&mut runtime);
    Ok(())
}

#[cfg(unix)]
#[test]
fn d02_approval_origin_is_absent_when_user_confirmation_cannot_commit() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root.clone())?;
    let presentation = app.core.spaces().system_root.join("presentation");
    let origin = presentation.join("provider-approval-origin-v1.bin");
    desktop(&mut app, &mut runtime)?;
    apps(&mut app, &mut runtime)?;
    act(&mut app, &mut runtime, "save", "revoke")?;
    act(&mut app, &mut runtime, "save", "allow")?;
    let confirm = request(&mut app, &mut runtime, "save", "confirm")?;
    fail_write(&mut app, &mut runtime, confirm);
    assert!(!origin.exists());
    assert!(confirmed_save_origin(&mut app).is_none());
    app.close(&mut runtime);
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root)?;
    assert!(!origin.exists());
    assert!(!app.provider_allowed(Save));
    assert!(confirmed_save_origin(&mut app).is_none());
    app.close(&mut runtime);
    Ok(())
}
