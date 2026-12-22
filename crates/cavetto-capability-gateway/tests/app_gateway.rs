use cavetto_capability_gateway::{AppGateway, GrantScope, PermissionState, StoredGrant};
use serde_json::json;
use std::fs::File;
use tempfile::tempdir;

// Opening a host-owned file handle requires an actual grant. No picker consent
// is injected, and no system clipboard or personal keyring is accessed.
fn acquire_file(app: &AppGateway, generation: &str) -> Result<String, String> {
    app.own_handle(
        generation,
        "file.picker",
        "file",
        tempfile::tempfile().unwrap(),
    )
}

#[test]
fn installation_binds_grants_and_generations_without_mixing_private_data() {
    let dir = tempdir().unwrap();
    let a_path = dir.path().join("a");
    let a = AppGateway::open_scoped(&a_path, "install-a", "one").unwrap();
    let b = AppGateway::open(&dir.path().join("b"), "one").unwrap();
    assert!(AppGateway::open_scoped(&a_path, "other", "two").is_err());

    let key = json!({"key": "../grants.json"});
    a.invoke(
        "one",
        "storage.app",
        "set",
        &json!({"key": "../grants.json", "value": "a"}),
    )
    .unwrap();
    assert_eq!(
        b.invoke("one", "storage.app", "get", &key).unwrap()["value"],
        json!(null)
    );
    assert!(a
        .invoke(
            "one",
            "file.picker",
            "read",
            &json!({"picked_path": "/tmp"})
        )
        .is_err());

    assert!(acquire_file(&a, "one").is_err());
    a.grant("one", "file.picker", GrantScope::Persistent)
        .unwrap();
    let handle = acquire_file(&a, "one").unwrap();
    assert!(a.is_handle_active("one", &handle));
    assert!(!b.is_handle_active("one", &handle));
    assert!(acquire_file(&b, "one").is_err());
    assert!(a
        .grant("stale", "clipboard", GrantScope::Persistent)
        .is_err());
    a.grant("one", "clipboard", GrantScope::Session).unwrap();
    a.shutdown();
    assert!(acquire_file(&a, "one").is_err());

    let next = AppGateway::open_scoped(&a_path, "install-a", "two").unwrap();
    assert!(acquire_file(&next, "one").is_err());
    let reopened = acquire_file(&next, "two").unwrap();
    assert!(next.is_handle_active("two", &reopened));
    assert!(!next.is_handle_active("two", &handle));
    assert_eq!(
        next.invoke("two", "storage.app", "get", &key).unwrap()["value"],
        "a"
    );
    assert!(next.invoke("two", "clipboard", "read", &json!({})).is_err());
    next.shutdown();

    let reinstalled = AppGateway::open_scoped(&a_path, "install-b", "three").unwrap();
    assert!(acquire_file(&reinstalled, "three").is_err());
    assert_eq!(
        reinstalled
            .invoke("three", "storage.app", "get", &key)
            .unwrap()["value"],
        "a"
    );
    drop(reinstalled);
    let restored = AppGateway::open_scoped(&a_path, "install-a", "four").unwrap();
    assert!(acquire_file(&restored, "four").is_err());
}

#[test]
fn revoke_os_denial_and_shutdown_release_actual_resources() {
    let dir = tempdir().unwrap();
    let a = AppGateway::open(&dir.path().join("a"), "one").unwrap();
    let b = AppGateway::open(&dir.path().join("b"), "one").unwrap();
    let lease = |gateway: &AppGateway, name: &str| {
        let path = dir.path().join(name);
        let file = File::create(&path).unwrap();
        let file = cavetto_capability_gateway::FileLock::acquire(file).unwrap();
        let other = File::open(path).unwrap();
        let id = gateway
            .own_handle("one", "clipboard", "stream", file)
            .unwrap();
        assert!(other.try_lock().is_err());
        assert!(gateway.is_handle_active("one", &id));
        assert!(!gateway.is_handle_active("stale", &id));
        (id, other)
    };

    for app in [&a, &b] {
        app.grant("one", "clipboard", GrantScope::Persistent)
            .unwrap();
    }
    let (a_id, a_file) = lease(&a, "a-file");
    let (b_id, b_file) = lease(&b, "b-file");
    assert!(!b.is_handle_active("one", &a_id));
    a.revoke("one", "clipboard").unwrap();
    assert!(!a.is_handle_active("one", &a_id));
    a_file.try_lock().unwrap();
    assert!(b_file.try_lock().is_err());
    assert!(b.is_handle_active("one", &b_id));

    a.grant("one", "clipboard", GrantScope::Session).unwrap();
    let (os_id, os_file) = lease(&a, "os-file");
    a.set_os_denied("one", "clipboard", true).unwrap();
    assert!(!a.is_handle_active("one", &os_id));
    os_file.try_lock().unwrap();
    assert!(a.grant("one", "clipboard", GrantScope::Session).is_err());
    a.set_os_denied("one", "clipboard", false).unwrap();
    assert!(a.invoke("one", "clipboard", "read", &json!({})).is_err());
    b.shutdown();
    b.shutdown();
    assert!(!b.is_handle_active("one", &b_id));
    b_file.try_lock().unwrap();
    let reopened = AppGateway::open(&dir.path().join("a"), "two");
    assert!(reopened.is_err());
    a.shutdown();
    let next = AppGateway::open(&dir.path().join("a"), "two").unwrap();
    assert!(next.invoke("two", "clipboard", "read", &json!({})).is_err());
}

#[test]
fn failed_grant_persistence_does_not_authorize_an_invocation() {
    let dir = tempdir().unwrap();
    let gateway = AppGateway::open(dir.path(), "one").unwrap();
    std::fs::create_dir(dir.path().join("grants.json")).unwrap();
    assert!(gateway
        .grant("one", "clipboard", GrantScope::Persistent)
        .is_err());
    assert!(gateway
        .invoke("one", "clipboard", "read", &json!({}))
        .is_err());
}

#[test]
fn only_trusted_host_selections_pass_picker_consent() {
    let dir = tempdir().unwrap();
    let gateway = AppGateway::open(dir.path(), "current").unwrap();
    let path = dir.path().join("selected.txt");
    assert!(gateway.picked_file("old", &path).is_err());
    gateway.picked_file("current", &path).unwrap();
    assert!(gateway
        .invoke(
            "current",
            "file.picker",
            "select",
            &json!({"picked_path": path})
        )
        .is_err());
    gateway
        .set_os_denied("current", "file.picker", true)
        .unwrap();
    assert!(gateway.picked_file("current", &path).is_err());
    gateway
        .set_os_denied("current", "file.picker", false)
        .unwrap();
    assert!(gateway.picked_file("current", &path).is_err());
    gateway
        .grant("current", "file.picker", GrantScope::Session)
        .unwrap();
    gateway.picked_file("current", &path).unwrap();
}

#[test]
fn explicit_revocation_overrides_implicit_storage_access() {
    let dir = tempdir().unwrap();
    let gateway = AppGateway::open(dir.path(), "one").unwrap();
    gateway.revoke("one", "storage.app").unwrap();
    assert!(gateway
        .invoke("one", "storage.app", "get", &json!({"key": "x"}))
        .is_err());
    gateway
        .grant("one", "storage.app", GrantScope::AllowOnce)
        .unwrap();
    gateway
        .invoke("one", "storage.app", "get", &json!({"key": "x"}))
        .unwrap();
    assert!(gateway
        .invoke("one", "storage.app", "get", &json!({"key": "x"}))
        .is_err());
}

#[test]
fn corrupted_private_data_is_preserved_for_recovery() {
    let dir = tempdir().unwrap();
    let gateway = AppGateway::open(dir.path(), "one").unwrap();
    let store = dir.path().join("storage/kv.json");
    std::fs::write(&store, b"{").unwrap();
    for action in ["get", "set"] {
        let error = gateway.invoke("one", "storage.app", action, &json!({"key":"x","value":"y"})).unwrap_err();
        assert!(error.starts_with("STORAGE_ERROR:"));
        assert_eq!(std::fs::read(&store).unwrap(), b"{");
    }
    gateway.revoke("one", "storage.app").unwrap();
    let error = gateway.invoke("one", "storage.app", "get", &json!({"key":"x"})).unwrap_err();
    assert!(!error.starts_with("STORAGE_ERROR:"));
    assert_eq!(std::fs::read(&store).unwrap(), b"{");
}

#[test]
fn interrupted_revocation_is_completed_before_loading_an_old_grant() {
    let dir = tempdir().unwrap();
    let gateway = AppGateway::open(dir.path(), "first").unwrap();
    gateway
        .grant("first", "clipboard", GrantScope::Persistent)
        .unwrap();
    gateway
        .grant("first", "file.picker", GrantScope::Persistent)
        .unwrap();
    let id = gateway
        .own_handle("first", "clipboard", "file", tempfile::tempfile().unwrap())
        .unwrap();

    // Interrupt at final rename, after the synced revocation record is written.
    let store = dir.path().join("grants.json");
    let previous = dir.path().join("old-grants");
    std::fs::rename(&store, &previous).unwrap();
    std::fs::create_dir(&store).unwrap();
    assert!(gateway.revoke("first", "clipboard").is_err());
    assert!(!gateway.is_handle_active("first", &id));
    assert!(gateway
        .invoke("first", "clipboard", "read", &json!({}))
        .is_err());
    gateway.shutdown();
    assert!(AppGateway::open(dir.path(), "second").is_err());

    std::fs::remove_dir(&store).unwrap();
    std::fs::rename(previous, &store).unwrap();
    let next = AppGateway::open(dir.path(), "second").unwrap();
    assert!(gateway
        .grant("first", "clipboard", GrantScope::Persistent)
        .is_err());
    assert!(next
        .grant("first", "clipboard", GrantScope::Persistent)
        .is_err());
    assert!(next
        .invoke("second", "clipboard", "read", &json!({}))
        .is_err());
    acquire_file(&next, "second").unwrap();
    next.shutdown();
    let last = AppGateway::open(dir.path(), "third").unwrap();
    assert!(last
        .invoke("third", "clipboard", "read", &json!({}))
        .is_err());
    acquire_file(&last, "third").unwrap();
}

#[test]
fn replacing_storage_preserves_previous_snapshot_and_ignores_partial_staging() {
    let dir = tempdir().unwrap();
    let gateway = AppGateway::open(dir.path(), "first").unwrap();
    let put = |value| {
        gateway
            .invoke(
                "first",
                "storage.app",
                "set",
                &json!({"key": "x", "value": value}),
            )
            .unwrap()
    };
    put("before");
    let storage = dir.path().join("storage");
    let snapshot = storage.join("snapshot");
    std::fs::hard_link(storage.join("kv.json"), &snapshot).unwrap();
    put("after");
    let old: serde_json::Value = serde_json::from_slice(&std::fs::read(snapshot).unwrap()).unwrap();
    assert_eq!(old["x"], "before");

    let mut partial = tempfile::NamedTempFile::new_in(&storage).unwrap();
    std::io::Write::write_all(&mut partial, b"{").unwrap();
    gateway.shutdown();
    let next = AppGateway::open(dir.path(), "second").unwrap();
    assert_eq!(
        next.invoke("second", "storage.app", "get", &json!({"key": "x"}))
            .unwrap()["value"],
        "after"
    );
}

#[test]
fn explicit_release_restores_capacity_without_revoking_the_grant() {
    let dir = tempdir().unwrap();
    let gateway = AppGateway::open(dir.path(), "current").unwrap();
    let acquire = || gateway.own_handle("current", "storage.app", "reader", ());
    let first = acquire().unwrap();
    for _ in 1..256 {
        acquire().unwrap();
    }
    assert!(acquire().is_err());
    assert!(gateway.release_handle("old", &first).is_err());
    assert!(gateway.is_handle_active("current", &first));
    assert!(gateway.release_handle("current", &first).unwrap());
    assert!(!gateway.release_handle("current", &first).unwrap());
    assert!(!gateway.is_handle_active("current", &first));
    assert!(acquire().is_ok());
}

#[test]
fn historical_credential_grants_and_plaintext_cannot_reenable_an_unavailable_store() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let initial = AppGateway::open(root, "old").unwrap();
    initial.shutdown();
    let capability = "credentials.secure";
    let legacy_grant = StoredGrant {
        capability_id: capability.into(),
        state: PermissionState::Granted,
        scope: GrantScope::Persistent,
        updated_utc: "2026-01-01T00:00:00Z".into(),
    };
    let persisted = serde_json::to_vec(&json!({"grants":{(capability):legacy_grant}})).unwrap();
    std::fs::write(root.join("grants.json"), &persisted).unwrap();
    let legacy = [
        ".secure_credentials.json",
        ".keychain_scoped.json",
        ".dpapi_scoped.json",
    ];
    let original = br#"{"token":"legacy-fixture"}"#;
    for filename in legacy {
        std::fs::write(root.join("storage").join(filename), original).unwrap();
    }
    let app = AppGateway::open(root, "current").unwrap();
    for action in ["get", "set", "delete"] {
        let error = app
            .invoke(
                "current",
                capability,
                action,
                &json!({
                    "key":"token", "value":"replacement-fixture"
                }),
            )
            .unwrap_err();
        assert!(error.contains("UNSUPPORTED_CAPABILITY"));
        assert!(!error.contains("fixture"));
    }
    assert!(app
        .grant("current", capability, GrantScope::Persistent)
        .is_err());
    assert!(app.own_handle("current", capability, "vault", ()).is_err());
    assert!(app.permissions().pending_prompts().is_empty());
    app.shutdown();
    assert_eq!(std::fs::read(root.join("grants.json")).unwrap(), persisted);
    for filename in legacy {
        assert_eq!(
            std::fs::read(root.join("storage").join(filename)).unwrap(),
            original
        );
    }
    assert!(!root.join("storage/kv.json").exists());
}

#[test]
fn staged_sessions_never_persist_credential_or_grant_files() {
    let dir = tempdir().unwrap();
    let storage = dir.path().join("storage");
    let app = AppGateway::session(storage.clone(), "staged").unwrap();
    assert!(app
        .grant("staged", "credentials.secure", GrantScope::Persistent)
        .is_err());
    assert!(app
        .invoke(
            "staged",
            "credentials.secure",
            "set",
            &json!({
                "key":"test", "value":"fixture"
            })
        )
        .is_err());
    app.shutdown();
    assert_eq!(std::fs::read_dir(storage).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn signed_launch_preserves_pending_revocation_until_exclusive_reinstall() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let open =
        |id| AppGateway::open_declared_with_storage(root, root.join("business"), id, "gen", &[]);
    let live = open("first").unwrap();
    assert_eq!(
        AppGateway::rebind_retained(root, "next")
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::WouldBlock
    );
    drop(live);

    let owner = root.join("grant-owner");
    let pending = root.join("grants.json.revoking");
    std::fs::remove_file(&owner).unwrap();
    std::fs::write(&pending, b"interrupted revocation").unwrap();
    assert_eq!(
        open("first").err().unwrap().kind(),
        std::io::ErrorKind::InvalidData
    );
    assert!(!owner.exists());
    assert_eq!(std::fs::read(&pending).unwrap(), b"interrupted revocation");

    AppGateway::rebind_retained(root, "next").unwrap();
    assert!(!pending.exists());
    assert_eq!(
        open("first").err().unwrap().kind(),
        std::io::ErrorKind::InvalidData
    );
    assert!(open("next").is_ok());
}

#[test]
fn picker_restore_respects_os_denial_and_retires_old_selections() {
    let dir = tempdir().unwrap();
    let app = AppGateway::open(dir.path(), "now").unwrap();
    let selection = app.begin_web_selection("now").unwrap();
    app.set_os_denied("now", "file.picker", true).unwrap();
    assert!(app.restore_file_requests("now").is_err());
    app.set_os_denied("now", "file.picker", false).unwrap();
    assert!(app.restore_file_requests("old").is_err());
    assert!(app.begin_web_selection("now").is_err());
    app.restore_file_requests("now").unwrap();
    assert!(app.confirm_web_selection("now", selection).is_err());
    assert!(app.restore_file_requests("now").is_err());
    let fresh = app.begin_web_selection("now").unwrap();
    app.confirm_web_selection("now", fresh).unwrap();
    assert!(
        !app.permissions()
            .evaluate(app.execution_context(), "file.picker", None, None, false,)
            .allowed
    );
}
